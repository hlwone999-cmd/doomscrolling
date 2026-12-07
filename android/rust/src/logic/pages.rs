//! Page tracking (port of `PageTracker` / `FeedPipeline`). Never reads text.
//!
//! A new video needs BOTH movement evidence (a scroll that moves, or a probe
//! that saw two pages mid-swipe) and a changed page (index or signature).
//! Evidence and page change are correlated in either order (BUG-005/006).

use super::engine::{CountingEngine, EngineSink};

pub const MOTION_WINDOW_MS: i64 = 1_500;
pub const PENDING_WINDOW_MS: i64 = 1_000;
pub const TAIL_MS: i64 = 300;

#[derive(Clone, Debug, PartialEq)]
pub struct PageResult {
    pub position: i32,
    pub changed: bool,
    pub reason: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scroll {
    Noise,
    Tail,
    Moving,
    NewIndex,
}

impl Scroll {
    pub fn is_motion(self) -> bool {
        matches!(self, Scroll::Moving | Scroll::NewIndex)
    }
    pub fn name(self) -> &'static str {
        match self {
            Scroll::Noise => "NOISE",
            Scroll::Tail => "TAIL",
            Scroll::Moving => "MOVING",
            Scroll::NewIndex => "NEW_INDEX",
        }
    }
}

#[derive(Default)]
pub struct PageTracker<T: Clone + PartialEq> {
    pub position: i32,
    pub previous_position: Option<i32>,
    pub scroll_events: i64,
    pub tail_events: i64,
    pub page_changes: i32,
    pub late_confirmations: i32,
    pub rejected_changes: i32,
    pub last_motion_at: Option<i64>,
    pub last_page_change_at: Option<i64>,
    pub pending_since: Option<i64>,
    last_signature: Option<Vec<T>>,
    last_index: Option<i32>,
    scroll_index: Option<i32>,
    delta_sum: i32,
    mid_upper: Option<T>,
    mid_lower: Option<T>,
    pending_signature: Option<Vec<T>>,
    pending_index: Option<i32>,
    top_varies: bool,
}

impl<T: Clone + PartialEq> PageTracker<T> {
    pub fn new() -> Self {
        PageTracker {
            position: 0,
            previous_position: None,
            scroll_events: 0,
            tail_events: 0,
            page_changes: 0,
            late_confirmations: 0,
            rejected_changes: 0,
            last_motion_at: None,
            last_page_change_at: None,
            pending_since: None,
            last_signature: None,
            last_index: None,
            scroll_index: None,
            delta_sum: 0,
            mid_upper: None,
            mid_lower: None,
            pending_signature: None,
            pending_index: None,
            top_varies: false,
        }
    }

    pub fn reset(&mut self) {
        self.position = 0;
        self.previous_position = None;
        self.rebase();
    }

    pub fn rebase(&mut self) {
        self.last_signature = None;
        self.last_index = None;
        self.top_varies = false;
        self.clear_motion();
        self.clear_pending();
    }

    pub fn on_scroll(&mut self, from_index: i32, to_index: i32, delta_y: i32, now: i64) -> Scroll {
        self.scroll_events += 1;
        let settled = if from_index >= 0 && from_index == to_index { Some(from_index) } else { None };
        let reference = self.scroll_index.or(self.last_index);
        let new_index = matches!((settled, reference), (Some(s), Some(r)) if s != r);
        let moving = delta_y != 0 || (from_index >= 0 && to_index >= 0 && from_index != to_index) || new_index;
        if settled.is_some() {
            self.scroll_index = settled;
        }
        if !moving {
            return Scroll::Noise;
        }
        if let Some(changed_at) = self.last_page_change_at {
            if now >= changed_at && now - changed_at < TAIL_MS {
                self.tail_events += 1;
                return Scroll::Tail;
            }
        }
        self.last_motion_at = Some(now);
        self.delta_sum += delta_y;
        if new_index { Scroll::NewIndex } else { Scroll::Moving }
    }

    pub fn on_mid_swipe(&mut self, upper: T, lower: T, now: i64) {
        self.last_motion_at = Some(now);
        self.mid_upper = Some(upper);
        self.mid_lower = Some(lower);
    }

    pub fn on_settled(&mut self, signature: Vec<T>, row: Option<i32>, now: i64) -> PageResult {
        let index = row.or(self.scroll_index);
        let Some(_) = &self.last_signature else {
            self.last_signature = Some(signature);
            self.last_index = index;
            self.clear_motion();
            self.clear_pending();
            return self.result(false, "video on entry".into());
        };
        let motion_at = self.last_motion_at;
        let moved = motion_at.is_some_and(|m| (0..=MOTION_WINDOW_MS).contains(&(now - m)));

        let since = self.pending_since;
        let mut late = false;
        let mut expired = String::new();
        if let Some(since) = since {
            let followed = motion_at.is_some_and(|m| m >= since && m - since <= PENDING_WINDOW_MS);
            if followed {
                late = true;
            } else if now - since > PENDING_WINDOW_MS {
                self.last_signature = self.pending_signature.take();
                if let Some(i) = self.pending_index {
                    self.last_index = Some(i);
                }
                self.rejected_changes += 1;
                self.clear_pending();
                expired = "; an earlier page change had no swipe evidence: not counted".into();
            }
        }

        let prev_sig = self.last_signature.clone().unwrap_or_default();
        let prev_index = self.last_index;
        let sig_changed = signature != prev_sig;
        let idx_changed = matches!((index, prev_index), (Some(a), Some(b)) if a != b);
        let top_changed = signature.first() != prev_sig.first();
        if sig_changed && !top_changed && !idx_changed && self.top_varies {
            self.last_signature = Some(signature);
            if index.is_some() {
                self.last_index = index;
            }
            self.clear_pending();
            return self.result(false, format!("same video (content inside the page was rebuilt){expired}"));
        }
        if !sig_changed && !idx_changed {
            if index.is_some() {
                self.last_index = index;
            }
            self.clear_pending();
            let base = if moved { "same video (swipe not finished or bounced back)" } else { "same video" };
            return self.result(false, format!("{base}{expired}"));
        }
        if !moved {
            if self.pending_since.is_none() {
                self.pending_since = Some(now);
            }
            self.pending_signature = Some(signature);
            self.pending_index = index;
            let waited = now - self.pending_since.unwrap();
            return self.result(
                false,
                format!(
                    "page structure changed without a swipe: not a new video yet (waiting {} ms more for swipe evidence)",
                    PENDING_WINDOW_MS - waited
                ),
            );
        }
        let (step, how) = if idx_changed {
            let (i, p) = (index.unwrap(), prev_index.unwrap());
            (i - p, format!("adapter position {p} → {i}"))
        } else if self.delta_sum != 0 {
            (if self.delta_sum > 0 { 1 } else { -1 }, "scroll direction".to_string())
        } else if self.mid_lower.as_ref().is_some_and(|l| signature.contains(l)) {
            (1, "next page came from below".into())
        } else if self.mid_upper.as_ref().is_some_and(|u| signature.contains(u)) {
            (-1, "previous page came from above".into())
        } else {
            (1, "direction unknown, taken as next".into())
        };
        let late_note = if late {
            format!(", swipe evidence {} ms after the new page", motion_at.unwrap() - since.unwrap())
        } else {
            String::new()
        };
        if late {
            self.late_confirmations += 1;
        }
        if top_changed {
            self.top_varies = true;
        }
        self.previous_position = Some(self.position);
        self.position += step;
        self.page_changes += 1;
        self.last_page_change_at = Some(now);
        self.last_signature = Some(signature);
        self.last_index = index;
        self.clear_motion();
        self.clear_pending();
        self.result(true, format!("page changed: {how}{late_note}"))
    }

    fn result(&self, changed: bool, reason: String) -> PageResult {
        PageResult { position: self.position, changed, reason }
    }

    fn clear_motion(&mut self) {
        self.last_motion_at = None;
        self.delta_sum = 0;
        self.mid_upper = None;
        self.mid_lower = None;
        self.scroll_index = None;
    }

    fn clear_pending(&mut self) {
        self.pending_since = None;
        self.pending_signature = None;
        self.pending_index = None;
    }
}

/// How the service feeds the pager into the counting engine.
pub struct FeedPipeline<T: Clone + PartialEq> {
    pub pages: PageTracker<T>,
    pub countable: bool,
    not_countable_why: String,
}

impl<T: Clone + PartialEq> Default for FeedPipeline<T> {
    fn default() -> Self {
        FeedPipeline { pages: PageTracker::new(), countable: true, not_countable_why: String::new() }
    }
}

impl<T: Clone + PartialEq> FeedPipeline<T> {
    pub fn set_countable(&mut self, allowed: bool, why: &str) {
        self.countable = allowed;
        self.not_countable_why = why.to_string();
    }

    pub fn key(position: i32) -> String {
        format!("p:{position}")
    }

    pub fn on_new_session(&mut self) {
        self.pages.reset();
    }

    pub fn on_enter_surface(&mut self) {
        self.pages.rebase();
    }

    pub fn on_pager_scroll(&mut self, engine: &mut CountingEngine, from: i32, to: i32, dy: i32, now: i64) -> Scroll {
        let s = self.pages.on_scroll(from, to, dy, now);
        if s.is_motion() && self.countable {
            engine.on_scroll(now);
        }
        s
    }

    pub fn on_mid_swipe(&mut self, engine: &mut CountingEngine, upper: T, lower: T, now: i64, sink: &mut dyn EngineSink) {
        self.pages.on_mid_swipe(upper, lower, now);
        if self.countable {
            engine.on_scroll(now);
        }
        engine.on_observe(None, now, sink);
    }

    pub fn on_settled_page(
        &mut self,
        engine: &mut CountingEngine,
        signature: Vec<T>,
        row: Option<i32>,
        now: i64,
        sink: &mut dyn EngineSink,
    ) -> PageResult {
        let mut r = self.pages.on_settled(signature, row, now);
        if r.changed {
            if self.countable {
                engine.on_scroll(now);
            } else {
                r.reason = format!("{}; not counted: {}", r.reason, self.not_countable_why);
            }
        }
        engine.on_observe(Some(&Self::key(r.position)), now, sink);
        r
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::logic::engine::tests::{engine, Rec};

    #[test]
    fn evidence_then_page_counts_once() {
        let (mut e, mut s) = (engine(), Rec::default());
        let mut p: FeedPipeline<i32> = FeedPipeline::default();
        e.on_surface("ig", "reels", 0, &mut s);
        p.on_settled_page(&mut e, vec![1], None, 10, &mut s);
        e.tick(400, &mut s);
        for (i, t) in [(2, 1000), (3, 2000), (4, 3000)] {
            p.on_pager_scroll(&mut e, -1, -1, 500, t);
            p.on_pager_scroll(&mut e, -1, -1, 300, t + 50);
            let r = p.on_settled_page(&mut e, vec![i], None, t + 100, &mut s);
            assert!(r.changed, "{}", r.reason);
            assert_eq!(p.on_pager_scroll(&mut e, -1, -1, 10, t + 150), Scroll::Tail);
            e.tick(t + 400, &mut s);
        }
        assert_eq!(s.counted, vec!["p:1", "p:2", "p:3"]);
    }

    #[test]
    fn page_first_then_late_evidence_counts() {
        let (mut e, mut s) = (engine(), Rec::default());
        let mut p: FeedPipeline<i32> = FeedPipeline::default();
        e.on_surface("tt", "f", 0, &mut s);
        p.on_settled_page(&mut e, vec![1], None, 10, &mut s);
        let r = p.on_settled_page(&mut e, vec![2], None, 1000, &mut s);
        assert!(!r.changed);
        p.on_pager_scroll(&mut e, -1, -1, 400, 1200);
        let r = p.on_settled_page(&mut e, vec![2], None, 1250, &mut s);
        assert!(r.changed, "{}", r.reason);
        e.tick(1600, &mut s);
        assert_eq!(s.counted, vec!["p:1"]);
        assert_eq!(p.pages.late_confirmations, 1);
    }

    #[test]
    fn rebuild_without_swipe_never_counts() {
        let (mut e, mut s) = (engine(), Rec::default());
        let mut p: FeedPipeline<i32> = FeedPipeline::default();
        e.on_surface("ig", "r", 0, &mut s);
        p.on_settled_page(&mut e, vec![1], None, 10, &mut s);
        p.on_settled_page(&mut e, vec![9], None, 500, &mut s);
        let r = p.on_settled_page(&mut e, vec![9], None, 2000, &mut s);
        assert!(!r.changed);
        e.tick(3000, &mut s);
        assert!(s.counted.is_empty());
        assert_eq!(p.pages.rejected_changes, 1);
    }

    #[test]
    fn index_change_from_scroll_event() {
        let mut t: PageTracker<i32> = PageTracker::new();
        t.on_settled(vec![1], Some(4), 0);
        assert_eq!(t.on_scroll(5, 5, 0, 100), Scroll::NewIndex);
        let r = t.on_settled(vec![1], None, 150);
        assert!(r.changed);
        assert_eq!(r.position, 1);
    }

    #[test]
    fn not_countable_screen_tracks_but_does_not_count() {
        let (mut e, mut s) = (engine(), Rec::default());
        let mut p: FeedPipeline<i32> = FeedPipeline::default();
        p.set_countable(false, "not the main feed");
        e.on_surface("tt", "f", 0, &mut s);
        p.on_settled_page(&mut e, vec![1], None, 10, &mut s);
        p.on_pager_scroll(&mut e, -1, -1, 400, 1000);
        let r = p.on_settled_page(&mut e, vec![2], None, 1100, &mut s);
        assert!(r.reason.contains("not counted"));
        e.tick(2000, &mut s);
        assert!(s.counted.is_empty());
    }
}
