//! Which scroll events are swipes of the watched pager, and whether the
//! screen is the app's main feed (ports of `ScrollSource` and `FeedContext`).

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Relation {
    Pager,
    PagerList,
    InsidePager,
    AroundPager,
    SizeOnly,
    Unrelated,
}

impl Relation {
    pub fn label(self) -> &'static str {
        match self {
            Relation::Pager => "the held pager",
            Relation::PagerList => "the pager's own list",
            Relation::InsidePager => "inside the pager",
            Relation::AroundPager => "a container around the pager",
            Relation::SizeOnly => "unrelated node of pager size",
            Relation::Unrelated => "unrelated smaller scroller",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Verdict {
    pub accepted: bool,
    pub indexes_usable: bool,
    pub why: String,
}

pub fn judge(relation: Relation, same_size: bool, horizontal_only: bool) -> Verdict {
    let v = |a, i, w: String| Verdict { accepted: a, indexes_usable: i, why: w };
    if horizontal_only {
        return v(false, false, "sideways scroll (tabs or carousel): not a video swipe".into());
    }
    match relation {
        Relation::Pager | Relation::PagerList => v(true, true, format!("from {}", relation.label())),
        Relation::Unrelated => v(false, false, format!("from {}: comments, captions or menus, not a swipe", relation.label())),
        _ if !same_size => v(false, false, format!("from {}: comments, captions or menus, not a swipe", relation.label())),
        _ => v(true, false, format!("from {} (same size): movement only, indexes ignored", relation.label())),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FeedKind {
    Unknown,
    MainFeed,
    Other,
}

pub const MIN_NAV_ITEMS: i32 = 4;

pub struct FeedContext {
    pub stable: FeedKind,
    pub last_items: i32,
    pub readings: i32,
    last: Option<FeedKind>,
}

impl Default for FeedContext {
    fn default() -> Self {
        FeedContext { stable: FeedKind::Unknown, last_items: -1, readings: 0, last: None }
    }
}

impl FeedContext {
    pub fn reset(&mut self) {
        *self = FeedContext::default();
    }

    pub fn on_reading(&mut self, nav_items: i32) -> FeedKind {
        if nav_items < 0 {
            return self.stable;
        }
        self.readings += 1;
        self.last_items = nav_items;
        let k = if nav_items >= MIN_NAV_ITEMS { FeedKind::MainFeed } else { FeedKind::Other };
        if Some(k) == self.last {
            self.stable = k;
        }
        self.last = Some(k);
        self.stable
    }

    pub fn describe(&self) -> String {
        match self.stable {
            FeedKind::Unknown => format!(
                "checking (bottom navigation items: {})",
                if self.last_items < 0 { "?".to_string() } else { self.last_items.to_string() }
            ),
            FeedKind::MainFeed => format!("main feed (bottom navigation, {} items)", self.last_items),
            FeedKind::Other => format!(
                "not the main feed: no bottom navigation ({} items; search, profile or detail view)",
                self.last_items
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn verdicts() {
        assert!(judge(Relation::Pager, false, false).indexes_usable);
        assert!(!judge(Relation::Pager, true, true).accepted);
        let a = judge(Relation::AroundPager, true, false);
        assert!(a.accepted && !a.indexes_usable);
        assert!(!judge(Relation::InsidePager, false, false).accepted);
        assert!(!judge(Relation::Unrelated, true, false).accepted);
    }

    #[test]
    fn feed_needs_two_readings() {
        let mut f = FeedContext::default();
        assert_eq!(f.on_reading(5), FeedKind::Unknown);
        assert_eq!(f.on_reading(5), FeedKind::MainFeed);
        assert_eq!(f.on_reading(0), FeedKind::MainFeed);
        assert_eq!(f.on_reading(0), FeedKind::Other);
        assert_eq!(f.on_reading(-1), FeedKind::Other);
    }
}
