//! The counting service (port of `ReelService`). The Android shim forwards
//! accessibility events here and carries out what this decides through
//! [`Host`]: dumping window structure, holding the pager node, timers, the
//! counter overlay, the counter card, the block screen and notifications.
//!
//! Everything runs on the service's main thread. Database writes are
//! synchronous (SQLite in WAL mode; one small transaction per video).

use crate::db::Db;
use crate::diag::{self, DiagState};
use crate::logic::day;
use crate::logic::engine::{CountingEngine, EndReason, EngineConfig};
use crate::logic::goals::{self, GoalDecision};
use crate::logic::pages::{FeedPipeline, Scroll};
use crate::logic::rules::{AppRule, Rules};
use crate::logic::scroll::{judge, FeedContext, FeedKind, Relation};
use crate::logic::stats::{self, overlay_visible, OverlayMode};
use crate::logic::surface::{self, Match, Snapshot, SourceInfo};
use crate::logic::tree::{NodeId, Rect, Tree};
use crate::prefs::{self, Disclosure, OverlaySettings, Reminders};
use crate::strings::{t, tf};
use crate::writer::{Effect, Notice, Writer, ID_STOPPED};
use serde_json::json;
use std::collections::{HashMap, HashSet};

pub const OWN_PACKAGE: &str = "app.tidemark";
pub const TYPE_WINDOW_STATE_CHANGED: i32 = 32;
pub const TYPE_WINDOW_CONTENT_CHANGED: i32 = 2048;
pub const TYPE_VIEW_SCROLLED: i32 = 4096;

const CONTENT_THROTTLE_MS: i64 = 600;
const PROBE_AFTER_SCROLL_MS: i64 = 150;
const HEARTBEAT_MS: i64 = 5 * 60_000;
const SYNC_MS: i64 = 2_000;
const CANDIDATE_LOG_MS: i64 = 30_000;
const PROBE_THROTTLE_MS: i64 = 250;
const REJECT_LOG_MS: i64 = 3_000;
const FEED_CHECK_MS: i64 = 1_000;
const FEED_SECOND_READ_MS: i64 = 400;
const SCROLL_LOG_BUDGET: i32 = 15;
const SCROLL_LOG_MS: i64 = 3_000;
const DIAG_WRITE_MS: i64 = 500;

/// The Android side. One generic call keeps the JNI surface to a single method:
/// `op` names the action, `arg` is plain text or JSON, the answer is text ("" = none).
pub trait Host {
    fn call(&mut self, op: &str, arg: &str) -> String;
}

fn host_tree(h: &mut dyn Host, op: &str, arg: &str) -> Option<Tree> {
    let s = h.call(op, arg);
    if s.is_empty() { None } else { Tree::parse(&s) }
}

fn timer(h: &mut dyn Host, name: &str, delay_ms: i64) {
    h.call("timer", &format!("{name} {delay_ms}"));
}

fn cancel(h: &mut dyn Host, name: &str) {
    timer(h, name, -1);
}

/// A scroll event as the shim reports it.
#[derive(Clone, Debug, Default)]
pub struct ScrollEvent {
    pub source: SourceInfo,
    pub from_index: i32,
    pub to_index: i32,
    pub item_count: i32,
    pub scroll_y: i32,
    pub dy: i32,
    pub dx: i32,
}

impl ScrollEvent {
    /// `id \t l,t,r,b \t anc1,anc2,... \t description` (id empty when the source is unknown).
    pub fn parse_source(s: &str) -> SourceInfo {
        let f: Vec<&str> = s.split('\t').collect();
        let id = f.first().and_then(|v| v.parse::<NodeId>().ok());
        let b: Vec<i32> = f.get(1).map(|v| v.split(',').filter_map(|x| x.parse().ok()).collect()).unwrap_or_default();
        let bounds = if b.len() == 4 { Rect::new(b[0], b[1], b[2], b[3]) } else { Rect::default() };
        let ancestors = f.get(2).map(|v| v.split(',').filter_map(|x| x.parse().ok()).collect()).unwrap_or_default();
        SourceInfo { id, bounds, ancestors, description: f.get(3).unwrap_or(&"").to_string() }
    }
}

struct Settings {
    consent: bool,
    paused_until: i64,
    enabled: HashSet<String>,
    overlay: OverlaySettings,
    reminders: Reminders,
}

pub struct Service {
    rules: Rules,
    engine: CountingEngine,
    w: Writer,
    pipeline: FeedPipeline<NodeId>,
    feed: FeedContext,
    s: Settings,
    data_version: i64,

    current: Option<Match>,
    match_pkg: Option<String>,
    match_rule: Option<AppRule>,
    foreground_tracked: Option<String>,
    engine_wants_overlay: bool,
    hidden_until_leave: bool,
    overlay_shown: bool,
    block_shown: bool,
    applied_blocking: Vec<i64>,
    last_pill: String,

    last_probe_request: i64,
    last_content_check: i64,
    last_feed_check: i64,
    scroll_log_budget: i32,
    last_scroll_log: i64,
    last_reject_log: i64,
    last_candidate_log: HashMap<String, i64>,

    nudge_token: i64,
    nudge_videos: i64,
    nudge_sent: bool,

    pub diag: DiagState,
    diag_written_at: i64,
    diag_dirty: bool,
    shut_down: bool,
}

impl Service {
    pub fn new(db: Db) -> Service {
        let rules = Rules::bundled();
        let config = EngineConfig { settle_ms: rules.settle_ms, ..EngineConfig::default() };
        let reset = prefs::reset_hour(&db);
        let engine = CountingEngine::new(config, Box::new(move |at| day::day_key(at, reset)));
        let w = Writer::new(db, rules.version);
        Service {
            rules,
            engine,
            w,
            pipeline: FeedPipeline::default(),
            feed: FeedContext::default(),
            s: Settings {
                consent: false,
                paused_until: 0,
                enabled: HashSet::new(),
                overlay: OverlaySettings {
                    mode: OverlayMode::Auto,
                    size: 1,
                    opacity_pct: 88,
                    show_timer: false,
                    position: None,
                },
                reminders: Reminders {
                    daily_summary: true,
                    daily_summary_minute: 1260,
                    weekly_report: true,
                    weekly_report_day: 7,
                    nudge_minutes: 20,
                    nudge_videos: 0,
                    goal_notices: true,
                },
            },
            data_version: -1,
            current: None,
            match_pkg: None,
            match_rule: None,
            foreground_tracked: None,
            engine_wants_overlay: false,
            hidden_until_leave: false,
            overlay_shown: false,
            block_shown: false,
            applied_blocking: Vec::new(),
            last_pill: String::new(),
            last_probe_request: 0,
            last_content_check: 0,
            last_feed_check: 0,
            scroll_log_budget: 0,
            last_scroll_log: 0,
            last_reject_log: 0,
            last_candidate_log: HashMap::new(),
            nudge_token: -1,
            nudge_videos: 0,
            nudge_sent: false,
            diag: DiagState::default(),
            diag_written_at: 0,
            diag_dirty: false,
            shut_down: false,
        }
    }

    pub fn db(&self) -> &Db {
        &self.w.db
    }

    fn log(&self, line: &str) {
        diag::log(line);
    }

    fn app_name(&self, pkg: Option<&str>) -> String {
        pkg.and_then(|p| self.w.names.get(p).cloned()).unwrap_or_else(|| "?".into())
    }

    // ---------------------------------------------------------------- lifecycle

    pub fn on_connected(&mut self, h: &mut dyn Host, now: i64) {
        self.w.close_dangling(now);
        self.log(&format!("service connected (rules v{})", self.rules.version));
        self.diag = DiagState { connected: true, connected_at: now, ..DiagState::default() };
        self.diag_dirty = true;
        h.call("cancel_notify", &ID_STOPPED.to_string());
        self.sync(h, now, true);
        let _ = self.w.db.set(prefs::HEARTBEAT, &now.to_string());
        timer(h, "heartbeat", HEARTBEAT_MS);
        timer(h, "sync", SYNC_MS);
        self.finish(h, now);
    }

    pub fn on_stop(&mut self, h: &mut dyn Host, now: i64) {
        if self.shut_down {
            return;
        }
        self.shut_down = true;
        self.log("service stopping");
        self.engine.stop(now, EndReason::ServiceStopped, &mut self.w);
        self.w.effects.clear();
        h.call("pill", &json!({"show": false}).to_string());
        h.call("card", &json!({"show": false}).to_string());
        h.call("block", &json!({"show": false}).to_string());
        self.diag.connected = false;
        self.diag.surface = None;
        self.diag.updated_at = now;
        diag::write_state(&self.diag);
    }

    /// Reload settings when another process (the app's screens) changed the database.
    fn sync(&mut self, h: &mut dyn Host, now: i64, force: bool) {
        let v = self.w.db.data_version();
        if !force && v == self.data_version {
            return;
        }
        self.data_version = v;
        let db = &self.w.db;
        let consent = prefs::disclosure(db) == Disclosure::Accepted;
        let paused_until = prefs::paused_until(db);
        let apps = db.apps().unwrap_or_default();
        let enabled: HashSet<String> = apps.iter().filter(|a| a.enabled).map(|a| a.package.clone()).collect();
        self.w.names = apps.iter().map(|a| (a.package.clone(), a.display_name.clone())).collect();
        let overlay = prefs::overlay(db);
        let reminders = prefs::reminders(db);
        let reset = prefs::reset_hour(db);
        if reset != self.w.reset_hour {
            self.w.reset_hour = reset;
            self.engine.set_day_key_fn(Box::new(move |at| day::day_key(at, reset)));
        }
        self.w.goal_notices = reminders.goal_notices;
        let was_consent = self.s.consent;
        self.s = Settings { consent, paused_until, enabled, overlay, reminders };
        if !consent && (was_consent || force) {
            self.stop_counting(h, now, EndReason::Paused);
        }
        if paused_until > now {
            self.stop_counting(h, now, EndReason::Paused);
        }
        if let Some(p) = self.match_pkg.clone() {
            if !self.s.enabled.contains(&p) {
                self.leave_surface(h, now);
            }
        }
        self.w.refresh(now);
        self.apply_block(h, now);
        self.refresh_overlay(h, now);
    }

    // ---------------------------------------------------------------- events

    pub fn on_event(&mut self, h: &mut dyn Host, event_type: i32, pkg: &str, now: i64) {
        self.handle(h, event_type, pkg, None, now);
    }

    pub fn on_scroll(&mut self, h: &mut dyn Host, pkg: &str, ev: ScrollEvent, now: i64) {
        self.handle(h, TYPE_VIEW_SCROLLED, pkg, Some(ev), now);
    }

    fn handle(&mut self, h: &mut dyn Host, event_type: i32, pkg: &str, scroll: Option<ScrollEvent>, now: i64) {
        if pkg == OWN_PACKAGE || self.shut_down {
            return;
        }
        self.sync(h, now, false);
        self.record_event(event_type, pkg, now);
        if !self.counting(now) {
            self.finish(h, now);
            return;
        }
        let rule = self.rules.for_package(pkg).filter(|_| self.s.enabled.contains(pkg)).cloned();
        if self.block_shown && rule.is_some() {
            self.foreground_tracked = Some(pkg.into());
            self.finish(h, now);
            return;
        }
        match event_type {
            TYPE_WINDOW_STATE_CHANGED => match rule {
                None => {
                    self.foreground_tracked = None;
                    self.hidden_until_leave = false;
                    self.leave_surface(h, now);
                }
                Some(r) => {
                    self.foreground_tracked = Some(pkg.into());
                    self.evaluate(h, &r, now);
                }
            },
            TYPE_WINDOW_CONTENT_CHANGED => {
                let Some(r) = rule else { return self.finish(h, now) };
                self.foreground_tracked = Some(pkg.into());
                if self.current.is_some() && self.match_pkg.as_deref() == Some(pkg) {
                    if now - self.last_probe_request < PROBE_THROTTLE_MS {
                        return self.finish(h, now);
                    }
                    self.last_probe_request = now;
                    if self.keep_match(h, pkg) {
                        timer(h, "probe", 0);
                    } else {
                        self.evaluate(h, &r, now);
                    }
                } else {
                    if now - self.last_content_check < CONTENT_THROTTLE_MS {
                        return self.finish(h, now);
                    }
                    self.last_content_check = now;
                    self.evaluate(h, &r, now);
                }
            }
            TYPE_VIEW_SCROLLED => {
                let Some(r) = rule else { return self.finish(h, now) };
                if self.current.is_some() && self.match_pkg.as_deref() == Some(pkg) {
                    let probed = match scroll {
                        Some(ev) => self.on_scroll_event(h, ev, now),
                        None => false,
                    };
                    if !probed {
                        timer(h, "probe", PROBE_AFTER_SCROLL_MS);
                    }
                } else if self.current.is_none() && now - self.last_content_check >= CONTENT_THROTTLE_MS {
                    self.last_content_check = now;
                    self.evaluate(h, &r, now);
                }
            }
            _ => {}
        }
        self.refresh_overlay(h, now);
        self.finish(h, now);
    }

    /// A scroll while the video screen is up. True when it already scheduled an immediate probe.
    fn on_scroll_event(&mut self, h: &mut dyn Host, ev: ScrollEvent, now: i64) -> bool {
        let m = self.current.clone().unwrap();
        let relation = surface::scroll_relation(&ev.source, &m);
        let same = surface::same_size(&ev.source, &m);
        let verdict = judge(relation, same, ev.dx != 0 && ev.dy == 0);
        let src = format!(
            "{} · from {} to {} of {} · scrollY {} · dY {} · dX {}",
            if ev.source.description.is_empty() { "unknown node" } else { &ev.source.description },
            ev.from_index, ev.to_index, ev.item_count, ev.scroll_y, ev.dy, ev.dx
        );
        let kind: Option<Scroll> = if !verdict.accepted {
            None
        } else if verdict.indexes_usable {
            Some(self.pipeline.on_pager_scroll(&mut self.engine, ev.from_index, ev.to_index, ev.dy, now))
        } else {
            Some(self.pipeline.on_pager_scroll(&mut self.engine, -1, -1, ev.dy, now))
        };
        let used = kind.map(|k| k.name()).unwrap_or("IGNORED");
        self.diag.scroll_source = Some(src.clone());
        self.diag.scroll_verdict = Some(format!("{}: {} → {used}", relation.label(), verdict.why));
        if verdict.accepted {
            self.diag.scroll_accepted += 1;
            self.diag.last_scroll_at = now;
            self.diag.last_scroll_kind = Some(used.into());
        } else {
            self.diag.scroll_ignored += 1;
        }
        self.diag_dirty = true;
        if self.scroll_log_budget > 0 || now - self.last_scroll_log >= SCROLL_LOG_MS {
            if self.scroll_log_budget > 0 {
                self.scroll_log_budget -= 1;
            }
            self.last_scroll_log = now;
            self.log(&format!("scroll {src}; {} → {used}; pager {}", relation.label(), m.description));
        }
        self.publish_pages();
        let _ = Relation::Unrelated;
        match kind {
            Some(k) if k == Scroll::NewIndex || (k.is_motion() && self.pipeline.pages.pending_since.is_some()) => {
                timer(h, "probe", 0);
                true
            }
            _ => false,
        }
    }

    pub fn on_timer(&mut self, h: &mut dyn Host, name: &str, now: i64) {
        if self.shut_down {
            return;
        }
        match name {
            "tick" => {
                self.engine.tick(now, &mut self.w);
            }
            "probe" => self.probe(h, now),
            "feed" => {
                if let Some(r) = self.match_rule.clone() {
                    self.check_feed(h, &r, now);
                }
            }
            "timer" => {
                if self.overlay_shown && self.s.overlay.show_timer {
                    self.send_pill(h, now);
                    timer(h, "timer", 1_000);
                }
                return self.flush_diag(h, now);
            }
            "heartbeat" => {
                let _ = self.w.db.set(prefs::HEARTBEAT, &now.to_string());
                timer(h, "heartbeat", HEARTBEAT_MS);
            }
            "sync" => {
                self.sync(h, now, false);
                // A pause that just ran out, or a snooze that ended: re-check the screen.
                if !self.w.blocking.is_empty() || self.block_shown {
                    self.w.evaluate_goals(now);
                    self.apply_block(h, now);
                }
                timer(h, "sync", SYNC_MS);
            }
            "diag" => return self.flush_diag(h, now),
            _ => {}
        }
        self.finish(h, now);
    }

    pub fn on_screen_off(&mut self, h: &mut dyn Host, now: i64) {
        self.current = None;
        self.foreground_tracked = None;
        h.call("card", &json!({"show": false}).to_string());
        self.engine.on_screen_off(now, &mut self.w);
        self.refresh_overlay(h, now);
        self.finish(h, now);
    }

    pub fn on_overlay_tap(&mut self, h: &mut dyn Host, now: i64) {
        let card = json!({
            "show": true,
            "session": tf("card_session", &[&self.engine.session_count(), &stats::timer(self.engine.session_active_ms(now))]),
            "today": tf("card_today", &[&self.w.today_total]),
            "pause": t("card_pause"),
            "hide": t("card_hide"),
            "open": t("card_open"),
            "cd": t("card_cd"),
        });
        h.call("card", &card.to_string());
    }

    pub fn on_overlay_moved(&mut self, x: f64, y: f64) {
        prefs::set_overlay_position(&self.w.db, Some((x, y)));
        self.s.overlay.position = Some((x, y));
    }

    pub fn on_card_action(&mut self, h: &mut dyn Host, action: &str, now: i64) {
        h.call("card", &json!({"show": false}).to_string());
        match action {
            "pause" => {
                prefs::set_paused_until(&self.w.db, now + 60 * 60_000);
                self.s.paused_until = now + 60 * 60_000;
                self.stop_counting(h, now, EndReason::Paused);
            }
            "hide" => {
                self.hidden_until_leave = true;
                self.refresh_overlay(h, now);
            }
            "open" => {
                h.call("open", "today");
            }
            _ => {}
        }
        self.finish(h, now);
    }

    pub fn on_block_action(&mut self, h: &mut dyn Host, action: &str, now: i64) {
        match action {
            "close" => {
                self.dismiss_block(h);
                h.call("home", "");
            }
            "breathe" => {
                self.dismiss_block(h);
                h.call("home", "");
                h.call("open", "breathe");
            }
            "snooze" => {
                let pkg = self.match_pkg.clone().or_else(|| self.foreground_tracked.clone());
                let hit = self
                    .w
                    .blocking
                    .iter()
                    .find(|d| d.pkg.is_none() || d.pkg == pkg)
                    .or_else(|| self.w.blocking.first())
                    .cloned();
                if let Some(hit) = hit {
                    if self.w.snooze(hit.goal_id, now) {
                        self.dismiss_block(h);
                    }
                }
                self.refresh_overlay(h, now);
            }
            _ => {}
        }
        self.finish(h, now);
    }

    // ---------------------------------------------------------------- detection

    fn counting(&mut self, now: i64) -> bool {
        if !self.s.consent {
            self.set_reason("not counting: data disclosure not accepted", now);
            return false;
        }
        if self.s.paused_until > now {
            self.set_reason("not counting: paused", now);
            return false;
        }
        true
    }

    fn record_event(&mut self, event_type: i32, pkg: &str, now: i64) {
        let name = match event_type {
            TYPE_WINDOW_STATE_CHANGED => "TYPE_WINDOW_STATE_CHANGED",
            TYPE_WINDOW_CONTENT_CHANGED => "TYPE_WINDOW_CONTENT_CHANGED",
            TYPE_VIEW_SCROLLED => "TYPE_VIEW_SCROLLED",
            _ => "OTHER",
        };
        if event_type == TYPE_WINDOW_STATE_CHANGED || self.diag.foreground_package.is_none() {
            self.diag.foreground_package = Some(pkg.into());
        }
        self.diag.last_event = Some(format!("{name} · {pkg}"));
        self.diag.last_event_at = now;
        self.diag.events_since_connect += 1;
        self.diag_dirty = true;
    }

    fn set_reason(&mut self, reason: &str, now: i64) {
        if self.diag.last_reason.as_deref() != Some(reason) {
            self.diag.last_reason = Some(reason.into());
            self.diag_dirty = true;
        }
        self.diag.last_reason_at = now;
    }

    fn keep_match(&mut self, h: &mut dyn Host, pkg: &str) -> bool {
        h.call("keep", pkg) == "1"
    }

    fn evaluate(&mut self, h: &mut dyn Host, rule: &AppRule, now: i64) {
        let pkg = rule.package_name.clone();
        if self.current.is_some()
            && self.match_pkg.as_deref() == Some(pkg.as_str())
            && self.engine.is_on_surface()
            && self.keep_match(h, &pkg)
        {
            self.engine.on_surface(&pkg, &rule.surface, now, &mut self.w);
            timer(h, "probe", PROBE_AFTER_SCROLL_MS);
            return;
        }
        let Some(tree) = host_tree(h, "window", &pkg) else {
            self.diag.surface = Some(format!("{}: window not readable", rule.name));
            self.diag_dirty = true;
            self.leave_surface(h, now);
            return;
        };
        let Some(found) = surface::find(&tree, rule) else {
            self.diag.surface = Some(format!("none in {}", rule.name));
            self.diag_dirty = true;
            let last = self.last_candidate_log.get(&pkg).copied().unwrap_or(0);
            if now - last >= CANDIDATE_LOG_MS {
                self.last_candidate_log.insert(pkg.clone(), now);
                self.log(&format!("no short-video screen in {}: {}", rule.name, surface::describe_candidates(&tree)));
            }
            self.leave_surface(h, now);
            return;
        };
        h.call("hold", &found.index.to_string());
        self.diag.surface = Some(format!("{}: {}", rule.name, found.describe()));
        self.diag_dirty = true;
        let entering = self.current.is_none() || self.match_pkg.as_deref() != Some(pkg.as_str()) || !self.engine.is_on_surface();
        let replaced = !entering && self.current.as_ref().map(|m| m.id) != Some(found.id);
        let desc = found.description.clone();
        self.current = Some(found.clone());
        self.match_pkg = Some(pkg.clone());
        self.match_rule = Some(rule.clone());
        self.engine.on_surface(&pkg, &rule.surface, now, &mut self.w);
        self.drain(h, now);
        if entering || replaced {
            self.pipeline.on_enter_surface();
            self.diag.pager_node = Some(desc.clone());
            if replaced {
                self.diag.pager_replaced += 1;
            }
        }
        if entering {
            self.feed.reset();
            self.check_feed(h, rule, now);
            timer(h, "feed", FEED_SECOND_READ_MS);
            self.scroll_log_budget = SCROLL_LOG_BUDGET;
            let vc = h.call("version", &pkg).parse::<i64>().ok();
            self.log(&format!(
                "surface {}: {} {desc}, {}, app v{}, verified={}",
                rule.name,
                found.describe(),
                self.feed.describe(),
                vc.map(|v| v.to_string()).unwrap_or_else(|| "?".into()),
                rule.is_verified(vc)
            ));
            timer(h, "probe", 0);
            self.apply_block(h, now);
        } else {
            if replaced {
                self.log(&format!("pager replaced in {}: now {desc}", rule.name));
            }
            timer(h, "probe", PROBE_AFTER_SCROLL_MS);
        }
    }

    /// Read the bottom navigation and decide whether swipes here count (rule countOnlyMainFeed).
    fn check_feed(&mut self, h: &mut dyn Host, rule: &AppRule, now: i64) {
        self.last_feed_check = now;
        let Some(tree) = host_tree(h, "window", &rule.package_name) else { return };
        let before = self.feed.stable;
        let items = surface::bottom_nav_items(&tree);
        let kind = self.feed.on_reading(items);
        let allowed = !rule.count_only_main_feed || kind == FeedKind::MainFeed;
        let why = if kind == FeedKind::Unknown {
            "still checking whether this is the main feed"
        } else {
            "not the main feed (video opened from search, a profile or a link)"
        };
        self.pipeline.set_countable(allowed, why);
        self.diag.feed_context = Some(format!(
            "{} · {}",
            self.feed.describe(),
            if allowed { "swipes count" } else { "swipes not counted" }
        ));
        self.diag_dirty = true;
        if kind != before {
            self.log(&format!(
                "screen in {}: {}, swipes {}",
                rule.name,
                self.feed.describe(),
                if allowed { "count" } else { "not counted" }
            ));
        }
    }

    fn leave_surface(&mut self, h: &mut dyn Host, now: i64) {
        self.current = None;
        self.match_pkg = None;
        self.match_rule = None;
        cancel(h, "probe");
        cancel(h, "feed");
        self.engine.on_off_surface(now);
        if self.block_shown && self.foreground_tracked.is_none() {
            self.dismiss_block(h);
        }
    }

    fn probe(&mut self, h: &mut dyn Host, now: i64) {
        let Some(m) = self.current.clone() else { return };
        let snap = host_tree(h, "held", "").and_then(|t| surface::snapshot(&t));
        if let Some(r) = self.match_rule.clone() {
            if now - self.last_feed_check >= FEED_CHECK_MS {
                self.check_feed(h, &r, now);
            }
        }
        let seen = match &snap {
            None => "nothing readable (loading)".to_string(),
            Some(Snapshot::MidSwipe { .. }) => "two pages on screen".to_string(),
            Some(Snapshot::Settled { described, row, .. }) => {
                format!("one page: {described}{}", row.map(|r| format!(", row {r}")).unwrap_or_default())
            }
        };
        self.diag.last_snapshot_at = now;
        self.diag.last_snapshot = Some(seen);
        self.diag_dirty = true;
        match snap {
            None => self.engine.on_observe(None, now, &mut self.w),
            Some(Snapshot::MidSwipe { upper, lower }) => {
                self.pipeline.on_mid_swipe(&mut self.engine, upper, lower, now, &mut self.w);
                self.diag.page_decision = Some("swipe in progress (two pages on screen)".into());
            }
            Some(Snapshot::Settled { signature, row, .. }) => {
                let r = self.pipeline.on_settled_page(&mut self.engine, signature, row, now, &mut self.w);
                let app = self.app_name(self.match_pkg.as_deref());
                if r.changed {
                    self.diag.last_page_change_at = now;
                    self.log(&format!(
                        "page {} → {} in {app}: {}",
                        self.pipeline.pages.previous_position.map(|p| p.to_string()).unwrap_or_else(|| "?".into()),
                        r.position,
                        r.reason
                    ));
                } else if (r.reason.contains("without a swipe") || r.reason.contains("no swipe evidence"))
                    && now - self.last_reject_log >= REJECT_LOG_MS
                {
                    self.last_reject_log = now;
                    let p = &self.pipeline.pages;
                    self.log(&format!(
                        "page not counted in {app}: {} (pager scroll events so far: {}, last evidence: {}, pager: {})",
                        r.reason,
                        p.scroll_events,
                        p.last_motion_at.map(|t| format!("{} ms ago", now - t)).unwrap_or_else(|| "none".into()),
                        m.description
                    ));
                }
                self.diag.page_decision = Some(r.reason);
            }
        }
        self.publish_pages();
    }

    fn publish_pages(&mut self) {
        let p = &self.pipeline.pages;
        let d = &mut self.diag;
        d.scroll_events = p.scroll_events;
        d.page_changes = p.page_changes as i64;
        d.previous_position = p.previous_position;
        d.position = p.position;
        d.motion_at = p.last_motion_at.unwrap_or(0);
        d.pending_since = p.pending_since.unwrap_or(0);
        d.tail_events = p.tail_events;
        d.late_confirmations = p.late_confirmations as i64;
        d.rejected_changes = p.rejected_changes as i64;
        self.diag_dirty = true;
    }

    fn stop_counting(&mut self, h: &mut dyn Host, now: i64, reason: EndReason) {
        self.current = None;
        self.engine.stop(now, reason, &mut self.w);
        h.call("card", &json!({"show": false}).to_string());
        self.drain(h, now);
        self.refresh_overlay(h, now);
    }

    // ---------------------------------------------------------------- display

    fn refresh_overlay(&mut self, h: &mut dyn Host, now: i64) {
        let in_tracked = self.foreground_tracked.is_some() && self.s.consent && self.s.paused_until <= now;
        let show = overlay_visible(
            self.s.overlay.mode,
            self.engine_wants_overlay,
            in_tracked,
            self.hidden_until_leave,
            self.block_shown,
        );
        if show != self.overlay_shown {
            self.overlay_shown = show;
            if show && self.s.overlay.show_timer {
                timer(h, "timer", 1_000);
            } else {
                cancel(h, "timer");
            }
        }
        self.send_pill(h, now);
    }

    fn send_pill(&mut self, h: &mut dyn Host, now: i64) {
        let o = &self.s.overlay;
        let goal = self.w.reels_goal.as_ref();
        let sev = stats::severity(self.w.today_total, goal.map(|g| g.value as i64), goal.map(|g| g.warn_at_pct).unwrap_or(80));
        let pill = if self.overlay_shown {
            json!({
                "show": true,
                "count": self.w.today_total.to_string(),
                "dot": sev.overlay_argb(),
                "timer": if o.show_timer { Some(stats::timer(self.engine.session_active_ms(now))) } else { None },
                "scale": stats::overlay_scale(o.size),
                "opacity": o.opacity_pct,
                "x": o.position.map(|p| p.0),
                "y": o.position.map(|p| p.1),
                "cd": tf("overlay_cd", &[&self.w.today_total]),
            })
        } else {
            json!({"show": false})
        };
        let s = pill.to_string();
        if s != self.last_pill {
            h.call("pill", &s);
            self.last_pill = s;
        }
    }

    fn dismiss_block(&mut self, h: &mut dyn Host) {
        if self.block_shown {
            self.block_shown = false;
            h.call("block", &json!({"show": false}).to_string());
        }
    }

    /// Show the block screen when a blocking goal covers the app on screen.
    fn apply_block(&mut self, h: &mut dyn Host, now: i64) {
        let pkg = self.match_pkg.clone();
        let hit: Option<GoalDecision> = if pkg.is_some() && self.engine.is_on_surface() {
            self.w.blocking.iter().find(|d| d.pkg.is_none() || d.pkg == pkg).cloned()
        } else {
            None
        };
        let Some(hit) = hit else {
            self.dismiss_block(h);
            return;
        };
        if self.block_shown {
            return;
        }
        let Some(goal) = self.w.db.goal(hit.goal_id) else { return };
        h.call("card", &json!({"show": false}).to_string());
        let day = self.w.day_key(now);
        let snoozed = self.w.db.count_goal_kind(goal.id, &day, "snoozed");
        let unit = t(if goal.is_minutes() { "unit_minutes" } else { "unit_videos" });
        let what = hit.pkg.as_deref().map(|p| self.app_name(Some(p))).unwrap_or_else(|| t("all_apps").to_string());
        let block = json!({
            "show": true,
            "used": hit.used,
            "title": t("block_title"),
            "body": tf("block_body", &[&hit.target, &unit, &what]),
            "close": t("block_close"),
            "breathe": t("block_breathe"),
            "snooze": if snoozed < goal.snoozes_per_day as i64 { Some(t("block_snooze")) } else { None },
        });
        h.call("block", &block.to_string());
        self.block_shown = true;
        self.w.record_blocked(goal.id, now);
        self.engine.stop(now, EndReason::GoalBlock, &mut self.w);
        self.current = None;
        self.drain(h, now);
        self.refresh_overlay(h, now);
    }

    fn check_nudge(&mut self, h: &mut dyn Host, now: i64) {
        if self.nudge_sent {
            return;
        }
        let active = self.engine.session_active_ms(now);
        let r = &self.s.reminders;
        if goals::nudge_due(active, self.nudge_videos as i32, r.nudge_minutes, r.nudge_videos, false) {
            self.nudge_sent = true;
            notify(h, &Notice::nudge(active / 60_000, self.nudge_videos));
        }
    }

    /// Act on what the engine and writer queued.
    fn drain(&mut self, h: &mut dyn Host, now: i64) {
        while !self.w.effects.is_empty() {
            let effects = std::mem::take(&mut self.w.effects);
            for e in effects {
                match e {
                    Effect::Overlay(v) => {
                        self.engine_wants_overlay = v;
                        if !v {
                            self.hidden_until_leave = false;
                            h.call("card", &json!({"show": false}).to_string());
                        }
                        self.refresh_overlay(h, now);
                    }
                    Effect::Note(r) => self.set_reason(&r, now),
                    Effect::Opened { token, pkg } => {
                        self.nudge_token = token;
                        self.nudge_videos = 0;
                        self.nudge_sent = false;
                        self.pipeline.on_new_session();
                        if let Ok(v) = h.call("version", &pkg).parse::<i64>() {
                            let _ = self.w.db.set_app_version(&pkg, v, now);
                        }
                    }
                    Effect::Counted { key, at, dwell_ms } => {
                        if self.engine.session_token() == Some(self.nudge_token) {
                            self.nudge_videos += 1;
                        }
                        self.diag.counted_since_connect += 1;
                        self.diag.last_count_at = at;
                        self.diag_dirty = true;
                        let app = self.app_name(self.match_pkg.as_deref());
                        self.log(&format!("counted {app} {key} ({dwell_ms} ms on screen)"));
                        self.send_pill(h, now);
                        self.check_nudge(h, at);
                    }
                    Effect::Touched { at } => self.check_nudge(h, at),
                    Effect::Widget => {
                        h.call("widget", "");
                    }
                    Effect::Notify(n) => notify(h, &n),
                    Effect::Log(l) => self.log(&l),
                }
            }
        }
        let mut after: Vec<i64> = self.w.blocking.iter().map(|d| d.goal_id).collect();
        after.sort_unstable();
        if self.applied_blocking != after {
            self.applied_blocking = after;
            self.apply_block(h, now);
        }
    }

    /// End of every entry point: act on effects, plan the next wake-up, save diagnostics.
    fn finish(&mut self, h: &mut dyn Host, now: i64) {
        self.drain(h, now);
        cancel(h, "tick");
        if let Some(deadline) = self.engine.next_deadline() {
            timer(h, "tick", (deadline - now).max(0));
        }
        self.flush_diag(h, now);
    }

    fn flush_diag(&mut self, h: &mut dyn Host, now: i64) {
        if !self.diag_dirty {
            return;
        }
        if now - self.diag_written_at >= DIAG_WRITE_MS {
            let s = &self.w.stats;
            self.diag.writes_accepted = s.accepted;
            self.diag.writes_written = s.written;
            self.diag.writes_duplicates = s.duplicates;
            self.diag.writes_failures = s.failures;
            self.diag.last_write_error = s.last_error.clone();
            self.diag.last_write_at = s.last_write_at;
            self.diag.last_write_ms = s.last_write_ms;
            self.diag.updated_at = now;
            diag::write_state(&self.diag);
            self.diag_written_at = now;
            self.diag_dirty = false;
        } else {
            timer(h, "diag", DIAG_WRITE_MS);
        }
    }
}

pub fn notify(h: &mut dyn Host, n: &Notice) {
    if let Ok(s) = serde_json::to_string(n) {
        h.call("notify", &s);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::logic::surface::tests::{reels_window, subtree};

    /// A fake phone: one Instagram window whose pages move as the test scrolls.
    struct Phone {
        tree: Tree,
        held: Option<usize>,
        calls: Vec<String>,
        pill: String,
        timers: HashMap<String, i64>,
    }

    impl Phone {
        fn new(pages: &[i32], offset: i32) -> Phone {
            Phone { tree: reels_window(pages, offset), held: None, calls: vec![], pill: String::new(), timers: HashMap::new() }
        }
    }

    impl Host for Phone {
        fn call(&mut self, op: &str, arg: &str) -> String {
            match op {
                "window" => self.tree.encode(),
                "hold" => {
                    self.held = arg.parse().ok();
                    "1".into()
                }
                "keep" => "1".into(),
                "held" => self.held.map(|i| subtree(&self.tree, i).encode()).unwrap_or_default(),
                "timer" => {
                    let (n, ms) = arg.split_once(' ').unwrap();
                    let ms: i64 = ms.parse().unwrap();
                    if ms < 0 {
                        self.timers.remove(n);
                    } else {
                        self.timers.insert(n.into(), ms);
                    }
                    String::new()
                }
                "pill" => {
                    self.pill = arg.into();
                    String::new()
                }
                _ => {
                    self.calls.push(format!("{op} {arg}"));
                    String::new()
                }
            }
        }
    }

    fn service() -> Service {
        let db = Db::open_in_memory().unwrap();
        prefs::set_disclosure(&db, Disclosure::Accepted, 0);
        Service::new(db)
    }

    const IG: &str = "com.instagram.android";

    fn settle(s: &mut Service, p: &mut Phone, now: i64) {
        s.on_timer(p, "probe", now);
        s.on_timer(p, "tick", now + 300);
    }

    #[test]
    fn counts_swipes_in_reels_and_shows_counter() {
        let mut s = service();
        let mut p = Phone::new(&[101, 102], 0);
        let t0 = 1_767_261_600_000; // 2026-01-01 10:00 UTC
        s.on_connected(&mut p, t0);
        s.on_event(&mut p, TYPE_WINDOW_STATE_CHANGED, IG, t0);
        assert!(s.current.is_some(), "pager found");
        settle(&mut s, &mut p, t0 + 10);
        assert!(p.pill.contains("\"show\":true"), "counter shown: {}", p.pill);

        // Swipe: mid-swipe, then the next page settles.
        p.tree = reels_window(&[101, 102], 1200);
        s.on_timer(&mut p, "probe", t0 + 1000);
        p.tree = reels_window(&[102, 103], 0);
        settle(&mut s, &mut p, t0 + 1300);
        assert_eq!(s.w.today_total, 1, "one video counted; log: {:?}", s.diag.page_decision);
        assert!(p.pill.contains("\"count\":\"1\""));

        // Same page again: nothing new.
        settle(&mut s, &mut p, t0 + 3000);
        assert_eq!(s.w.today_total, 1);

        // Leave the app: the session closes after the grace period.
        s.on_event(&mut p, TYPE_WINDOW_STATE_CHANGED, "com.android.launcher", t0 + 4000);
        assert!(s.current.is_none());
        s.on_timer(&mut p, "tick", t0 + 40_000);
        assert_eq!(s.db().recent_sessions(5).unwrap().iter().filter(|r| r.ended_reason.is_some()).count(), 1);
    }

    #[test]
    fn nothing_counts_without_consent_or_while_paused() {
        let db = Db::open_in_memory().unwrap();
        let mut s = Service::new(db);
        let mut p = Phone::new(&[101, 102], 0);
        let t0 = 1_767_261_600_000;
        s.on_connected(&mut p, t0);
        s.on_event(&mut p, TYPE_WINDOW_STATE_CHANGED, IG, t0);
        assert!(s.current.is_none());
        assert_eq!(s.diag.last_reason.as_deref(), Some("not counting: data disclosure not accepted"));
    }

    #[test]
    fn block_goal_shows_block_screen() {
        let mut s = service();
        let mut g = goals::Goal::new(0);
        g.value = 1;
        g.action = goals::ACTION_BLOCK.into();
        g.active_from_min = None;
        g.active_to_min = None;
        s.w.db.save_goal(&g).unwrap();
        let mut p = Phone::new(&[101, 102], 0);
        let t0 = 1_767_261_600_000;
        s.on_connected(&mut p, t0);
        s.on_event(&mut p, TYPE_WINDOW_STATE_CHANGED, IG, t0);
        settle(&mut s, &mut p, t0 + 10);
        p.tree = reels_window(&[101, 102], 1200);
        s.on_timer(&mut p, "probe", t0 + 1000);
        p.tree = reels_window(&[102, 103], 0);
        settle(&mut s, &mut p, t0 + 1300);
        assert!(s.block_shown, "calls: {:?}", p.calls);
        assert!(p.calls.iter().any(|c| c.starts_with("block {") && c.contains("\"show\":true")));
        s.on_block_action(&mut p, "snooze", t0 + 2000);
        assert!(!s.block_shown);
    }

    #[test]
    fn parses_scroll_source() {
        let s = ScrollEvent::parse_source("11\t0,0,1080,2400\t10,1\tRecyclerView");
        assert_eq!(s.id, Some(11));
        assert_eq!(s.bounds.h(), 2400);
        assert_eq!(s.ancestors, vec![10, 1]);
    }
}
