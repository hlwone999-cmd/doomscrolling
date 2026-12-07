//! Pure counting state machine (port of the Kotlin `CountingEngine`).
//!
//! The service feeds it signals, all on one thread:
//!   on_surface     the short-video screen of a tracked app is visible
//!   on_off_surface anything else is visible (feed, DMs, another app, home)
//!   on_scroll      the pager scrolled (the user moved)
//!   on_observe     the settled current video has this key (None = mid-swipe)
//!   tick           time passed; call at next_deadline()
//!
//! Counting rules:
//!   1. a video counts once it stays the current video for settle_ms
//!   2. the video on screen on arrival is marked seen but NOT counted
//!   3. the same key never counts twice in one session
//!   4. every count needs a swipe since the last settled video
//!   5. one session per screen visit; leaving for less than grace_ms keeps it
//!   6. keys of one kind per session, never mixed

use std::collections::HashSet;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EndReason {
    LeftSurface,
    AppSwitch,
    ScreenOff,
    GoalBlock,
    ServiceStopped,
    Paused,
    DayRollover,
}

impl EndReason {
    pub fn db(self) -> &'static str {
        match self {
            EndReason::LeftSurface => "left_surface",
            EndReason::AppSwitch => "app_switch",
            EndReason::ScreenOff => "screen_off",
            EndReason::GoalBlock => "goal_block",
            EndReason::ServiceStopped => "service_stopped",
            EndReason::Paused => "paused",
            EndReason::DayRollover => "day_rollover",
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct EngineConfig {
    pub settle_ms: i64,
    pub grace_ms: i64,
    pub hide_delay_ms: i64,
    pub touch_every_ms: i64,
}

impl Default for EngineConfig {
    fn default() -> Self {
        EngineConfig { settle_ms: 250, grace_ms: 30_000, hide_delay_ms: 1_500, touch_every_ms: 5_000 }
    }
}

pub trait EngineSink {
    fn open_session(&mut self, token: i64, pkg: &str, surface: &str, at: i64);
    fn count_video(&mut self, token: i64, item_key: &str, at: i64, dwell_ms: i64);
    fn touch_session(&mut self, token: i64, at: i64, active_ms: i64);
    fn close_session(&mut self, token: i64, ended_at: i64, active_ms: i64, reason: EndReason);
    fn overlay_visible(&mut self, visible: bool);
    /// Why the last observation did or didn't count. Diagnostics only.
    fn note(&mut self, _reason: &str) {}
}

struct Open {
    token: i64,
    pkg: String,
    surface: String,
    day_key: String,
    counted: HashSet<String>,
    key_kind: Option<char>,
    active_ms: i64,
    on_surface_since: Option<i64>,
    left_at: Option<i64>,
    last_touch_at: i64,
    may_count: bool,
    entry_unseen: bool,
}

pub struct CountingEngine {
    config: EngineConfig,
    day_key_of: Box<dyn Fn(i64) -> String + Send>,
    open: Option<Open>,
    next_token: i64,
    pending_key: Option<String>,
    pending_since: i64,
    overlay_shown: bool,
    hide_at: Option<i64>,
}

impl CountingEngine {
    pub fn new(config: EngineConfig, day_key_of: Box<dyn Fn(i64) -> String + Send>) -> Self {
        CountingEngine {
            config,
            day_key_of,
            open: None,
            next_token: 1,
            pending_key: None,
            pending_since: 0,
            overlay_shown: false,
            hide_at: None,
        }
    }

    pub fn set_day_key_fn(&mut self, f: Box<dyn Fn(i64) -> String + Send>) {
        self.day_key_of = f;
    }

    pub fn is_on_surface(&self) -> bool {
        self.open.as_ref().is_some_and(|o| o.on_surface_since.is_some())
    }
    pub fn current_package(&self) -> Option<&str> {
        self.open.as_ref().map(|o| o.pkg.as_str())
    }
    pub fn session_count(&self) -> usize {
        self.open.as_ref().map_or(0, |o| o.counted.len())
    }
    pub fn session_token(&self) -> Option<i64> {
        self.open.as_ref().map(|o| o.token)
    }

    pub fn session_active_ms(&self, now: i64) -> i64 {
        self.open.as_ref().map_or(0, |o| active_ms_at(o, now))
    }

    pub fn on_surface(&mut self, pkg: &str, surface: &str, now: i64, sink: &mut dyn EngineSink) {
        if self.open.as_ref().is_some_and(|o| o.pkg != pkg) {
            self.close_open(now, EndReason::AppSwitch, sink);
        }
        if let Some(o) = &self.open {
            if o.on_surface_since.is_none() {
                if let Some(left) = o.left_at {
                    if now - left >= self.config.grace_ms {
                        self.close_open(left, EndReason::LeftSurface, sink);
                    }
                }
            }
        }
        let today = (self.day_key_of)(now);
        if let Some(o) = &self.open {
            if o.day_key != today {
                let at = if o.on_surface_since.is_none() { o.left_at.unwrap_or(now) } else { now };
                self.close_open(at, EndReason::DayRollover, sink);
            }
        }
        if self.open.is_none() {
            let token = self.next_token;
            self.next_token += 1;
            self.open = Some(Open {
                token,
                pkg: pkg.to_string(),
                surface: surface.to_string(),
                day_key: today,
                counted: HashSet::new(),
                key_kind: None,
                active_ms: 0,
                on_surface_since: None,
                left_at: None,
                last_touch_at: now,
                may_count: false,
                entry_unseen: true,
            });
            sink.open_session(token, pkg, surface, now);
        }
        let o = self.open.as_mut().unwrap();
        if o.on_surface_since.is_none() {
            o.on_surface_since = Some(now);
            o.left_at = None;
            o.may_count = false;
            o.entry_unseen = true;
        }
        self.hide_at = None;
        self.set_overlay(true, sink);
    }

    pub fn on_off_surface(&mut self, now: i64) {
        if let Some(o) = self.open.as_mut() {
            if let Some(since) = o.on_surface_since {
                o.active_ms += now - since;
                o.on_surface_since = None;
                o.left_at = Some(now);
            }
        }
        self.pending_key = None;
        if self.overlay_shown && self.hide_at.is_none() {
            self.hide_at = Some(now + self.config.hide_delay_ms);
        }
    }

    pub fn on_scroll(&mut self, _now: i64) {
        let Some(o) = self.open.as_mut() else { return };
        if o.on_surface_since.is_none() {
            return;
        }
        o.may_count = true;
        self.pending_key = None;
    }

    pub fn on_observe(&mut self, key: Option<&str>, now: i64, sink: &mut dyn EngineSink) {
        let Some(o) = self.open.as_ref() else { return };
        if o.on_surface_since.is_none() {
            return;
        }
        let Some(key) = key else {
            self.pending_key = None;
            return;
        };
        if let Some(kind) = o.key_kind {
            if key.chars().next() != Some(kind) {
                sink.note(&format!("ignored {key}: this session uses {kind}: keys"));
                return;
            }
        }
        if self.pending_key.as_deref() == Some(key) {
            return;
        }
        self.pending_key = Some(key.to_string());
        self.pending_since = now;
    }

    /// Screen off ends the session at once (no grace).
    pub fn on_screen_off(&mut self, now: i64, sink: &mut dyn EngineSink) {
        self.on_off_surface(now);
        if let Some(at) = self.open.as_ref().map(|o| o.left_at.unwrap_or(now)) {
            self.close_open(at, EndReason::ScreenOff, sink);
        }
        self.hide_overlay_now(sink);
    }

    /// Service stopping, tracking paused, disclosure withdrawn, goal block.
    pub fn stop(&mut self, now: i64, reason: EndReason, sink: &mut dyn EngineSink) {
        if self.open.is_some() {
            if self.open.as_ref().unwrap().on_surface_since.is_some() {
                self.on_off_surface(now);
            }
            let at = self.open.as_ref().unwrap().left_at.unwrap_or(now);
            self.close_open(at, reason, sink);
        }
        self.hide_overlay_now(sink);
    }

    pub fn tick(&mut self, now: i64, sink: &mut dyn EngineSink) {
        if let Some(h) = self.hide_at {
            if now >= h {
                self.hide_overlay_now(sink);
            }
        }
        let Some(o) = self.open.as_ref() else { return };
        if o.on_surface_since.is_none() {
            if let Some(left) = o.left_at {
                if now - left >= self.config.grace_ms {
                    self.close_open(left, EndReason::LeftSurface, sink);
                }
            }
            return;
        }
        if o.day_key != (self.day_key_of)(now) {
            let (pkg, surface) = (o.pkg.clone(), o.surface.clone());
            self.on_off_surface(now);
            self.close_open(now, EndReason::DayRollover, sink);
            self.on_surface(&pkg, &surface, now, sink);
            return;
        }
        if let Some(key) = self.pending_key.clone() {
            if now - self.pending_since >= self.config.settle_ms {
                self.pending_key = None;
                self.commit(&key, now, sink);
            }
        }
        let every = self.config.touch_every_ms;
        if let Some(o) = self.open.as_mut() {
            if now - o.last_touch_at >= every {
                o.last_touch_at = now;
                let (token, active) = (o.token, active_ms_at(o, now));
                sink.touch_session(token, now, active);
            }
        }
    }

    /// The earliest time tick() has something to do, or None.
    pub fn next_deadline(&self) -> Option<i64> {
        let mut best = self.hide_at;
        let mut consider = |t: i64| best = Some(best.map_or(t, |b| b.min(t)));
        if self.pending_key.is_some() {
            consider(self.pending_since + self.config.settle_ms);
        }
        if let Some(o) = &self.open {
            if o.on_surface_since.is_none() {
                if let Some(left) = o.left_at {
                    consider(left + self.config.grace_ms);
                }
            } else {
                consider(o.last_touch_at + self.config.touch_every_ms);
            }
        }
        best
    }

    fn commit(&mut self, key: &str, now: i64, sink: &mut dyn EngineSink) {
        let pending_since = self.pending_since;
        let o = self.open.as_mut().unwrap();
        let first = key.chars().next();
        if !o.may_count {
            if o.entry_unseen {
                o.entry_unseen = false;
                if o.counted.insert(key.to_string()) && o.key_kind.is_none() {
                    o.key_kind = first;
                }
                sink.note(&format!("not counted {key}: video shown on arrival (counting starts with the first swipe)"));
            } else {
                sink.note(&format!("not counted {key}: no swipe since the last count"));
            }
            return;
        }
        o.entry_unseen = false;
        o.may_count = false;
        if !o.counted.insert(key.to_string()) {
            sink.note(&format!("not counted {key}: already counted in this session"));
            return;
        }
        if o.key_kind.is_none() {
            o.key_kind = first;
        }
        let token = o.token;
        sink.note(&format!("counted {key} after {} ms on screen", now - pending_since));
        sink.count_video(token, key, now, now - pending_since);
    }

    fn close_open(&mut self, ended_at: i64, reason: EndReason, sink: &mut dyn EngineSink) {
        let Some(mut o) = self.open.take() else { return };
        if let Some(since) = o.on_surface_since.take() {
            o.active_ms += ended_at - since;
        }
        sink.close_session(o.token, ended_at, o.active_ms, reason);
        self.pending_key = None;
    }

    fn set_overlay(&mut self, visible: bool, sink: &mut dyn EngineSink) {
        if self.overlay_shown == visible {
            return;
        }
        self.overlay_shown = visible;
        sink.overlay_visible(visible);
    }

    fn hide_overlay_now(&mut self, sink: &mut dyn EngineSink) {
        self.hide_at = None;
        self.set_overlay(false, sink);
    }
}

fn active_ms_at(o: &Open, now: i64) -> i64 {
    o.active_ms + o.on_surface_since.map_or(0, |s| now - s)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    #[derive(Default)]
    pub struct Rec {
        pub events: Vec<String>,
        pub counted: Vec<String>,
    }
    impl EngineSink for Rec {
        fn open_session(&mut self, token: i64, pkg: &str, _s: &str, at: i64) {
            self.events.push(format!("open {token} {pkg} {at}"));
        }
        fn count_video(&mut self, _t: i64, key: &str, _at: i64, _d: i64) {
            self.counted.push(key.to_string());
        }
        fn touch_session(&mut self, _t: i64, _at: i64, _a: i64) {}
        fn close_session(&mut self, token: i64, ended_at: i64, active: i64, r: EndReason) {
            self.events.push(format!("close {token} {ended_at} {active} {}", r.db()));
        }
        fn overlay_visible(&mut self, v: bool) {
            self.events.push(format!("overlay {v}"));
        }
    }

    pub fn engine() -> CountingEngine {
        CountingEngine::new(EngineConfig::default(), Box::new(|_| "2026-01-01".into()))
    }

    fn settle(e: &mut CountingEngine, s: &mut Rec, key: &str, t: i64) {
        e.on_observe(Some(key), t, s);
        e.tick(t + 300, s);
    }

    #[test]
    fn arrival_video_is_not_counted_and_swipes_are() {
        let (mut e, mut s) = (engine(), Rec::default());
        e.on_surface("ig", "reels", 0, &mut s);
        settle(&mut e, &mut s, "p:0", 10);
        assert!(s.counted.is_empty());
        e.on_scroll(1000);
        settle(&mut e, &mut s, "p:1", 1100);
        e.on_scroll(2000);
        settle(&mut e, &mut s, "p:2", 2100);
        assert_eq!(s.counted, vec!["p:1", "p:2"]);
    }

    #[test]
    fn no_count_without_swipe_and_no_double_count() {
        let (mut e, mut s) = (engine(), Rec::default());
        e.on_surface("ig", "reels", 0, &mut s);
        settle(&mut e, &mut s, "p:0", 10);
        settle(&mut e, &mut s, "p:5", 500); // key changed without a swipe
        e.on_scroll(1000);
        settle(&mut e, &mut s, "p:1", 1100);
        e.on_scroll(1500);
        settle(&mut e, &mut s, "p:1", 1600); // swiped back to the same video
        assert_eq!(s.counted, vec!["p:1"]);
    }

    #[test]
    fn grace_keeps_session_and_expiry_closes_it() {
        let (mut e, mut s) = (engine(), Rec::default());
        e.on_surface("ig", "reels", 0, &mut s);
        e.on_off_surface(1000);
        e.on_surface("ig", "reels", 5000, &mut s);
        assert_eq!(s.events.iter().filter(|x| x.starts_with("open")).count(), 1);
        e.on_off_surface(6000);
        e.tick(6000 + 30_000, &mut s);
        assert!(s.events.iter().any(|x| x == "close 1 6000 2000 left_surface"));
    }

    #[test]
    fn app_switch_closes_and_reopens() {
        let (mut e, mut s) = (engine(), Rec::default());
        e.on_surface("ig", "reels", 0, &mut s);
        e.on_surface("yt", "shorts", 100, &mut s);
        assert!(s.events.iter().any(|x| x.ends_with("app_switch")));
        assert!(s.events.iter().any(|x| x.starts_with("open 2 yt")));
    }

    #[test]
    fn overlay_hides_after_delay() {
        let (mut e, mut s) = (engine(), Rec::default());
        e.on_surface("ig", "reels", 0, &mut s);
        e.on_off_surface(100);
        assert_eq!(e.next_deadline(), Some(1600));
        e.tick(1600, &mut s);
        assert_eq!(s.events.last().unwrap(), "overlay false");
    }
}
