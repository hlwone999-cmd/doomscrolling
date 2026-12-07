//! Finds the short-video pager in a window tree and reads the current page
//! (port of the Kotlin `SurfaceDetector`). Structure only: bounds, class
//! names, view ids, scroll actions and collection positions. Never text.

use super::rules::AppRule;
use super::scroll::Relation;
use super::tree::*;

pub const SIGNATURE_DEPTH: usize = 4;
pub const PARENT_STEPS: usize = 8;

#[derive(Clone, Debug)]
pub struct Match {
    /// Index of the pager in the window tree it was found in.
    pub index: usize,
    pub id: NodeId,
    pub window_id: i32,
    pub bounds: Rect,
    pub by_hint: bool,
    pub class: String,
    pub view_id: Option<String>,
    /// Identity of the pager's inner list (ViewPager2's RecyclerView), or the pager itself.
    pub list_id: NodeId,
    /// Ancestors of the pager, nearest first (for scroll-source relations).
    pub ancestors: Vec<NodeId>,
    pub description: String,
}

impl Match {
    pub fn describe(&self) -> String {
        let cls = self.class.rsplit('.').next().unwrap_or("?");
        let id = self
            .view_id
            .as_deref()
            .map(|v| format!(" #{}", v.split_once(":id/").map_or(v, |(_, e)| e)))
            .unwrap_or_default();
        format!("{cls}{id}{}", if self.by_hint { " (id hint)" } else { " (structure)" })
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Snapshot {
    /// One page fills the pager: identities of its full-screen containers, and its row if exposed.
    Settled { signature: Vec<NodeId>, row: Option<i32>, described: String },
    /// Two pages share the screen: a swipe is in progress.
    MidSwipe { upper: NodeId, lower: NodeId },
}

fn fills_window(b: &Rect, w: &Rect) -> bool {
    b.h() as f32 >= w.h() as f32 * 0.8 && b.w() as f32 >= w.w() as f32 * 0.9
}

fn is_pager_like(n: &Node) -> bool {
    n.has(F_SCROLLABLE)
        || n.class.contains("RecyclerView")
        || n.class.contains("ViewPager")
        || n.flags & (VERTICAL | A_SCROLL_FORWARD | A_SCROLL_BACKWARD) != 0
}

fn is_horizontal_only(n: &Node) -> bool {
    if n.has(F_COLLECTION) && n.cols > 1 && n.rows <= 1 {
        return true;
    }
    n.flags & HORIZONTAL != 0 && n.flags & VERTICAL == 0
}

/// ViewPager2 wraps a RecyclerView of the same size: descend through such wrappers.
pub fn list_node(t: &Tree, pager: usize) -> usize {
    let mut node = pager;
    for _ in 0..3 {
        let n = t.get(node);
        if n.child_count != 1 || n.children.is_empty() {
            return node;
        }
        let c = t.get(n.children[0]);
        if (c.bounds.h() as f32) < n.bounds.h() as f32 * 0.95 {
            return node;
        }
        if !c.is_listish() {
            return node;
        }
        node = n.children[0];
    }
    node
}

fn max_child_fill_pct(t: &Tree, list: usize) -> i32 {
    let lb = t.get(list).bounds;
    if lb.h() <= 0 {
        return 0;
    }
    t.get(list)
        .children
        .iter()
        .filter_map(|&c| t.get(c).bounds.intersect(&lb))
        .map(|r| r.h() * 100 / lb.h())
        .max()
        .unwrap_or(0)
}

/// Visible nodes, breadth first (the dump is already in BFS order); a node
/// is skipped with its subtree when it or an ancestor is not visible.
fn visible_order(t: &Tree) -> Vec<usize> {
    let mut ok = vec![false; t.nodes.len()];
    let mut out = Vec::new();
    for (i, n) in t.nodes.iter().enumerate() {
        let parent_ok = n.parent.is_none_or(|p| ok[p]);
        if parent_ok && n.visible() {
            ok[i] = true;
            out.push(i);
        }
    }
    out
}

pub fn find(t: &Tree, rule: &AppRule) -> Option<Match> {
    let window = t.root().bounds;
    if window.is_empty() {
        return None;
    }
    let mut hinted: Option<Match> = None;
    let mut best: Option<Match> = None;
    let mut best_score = i32::MIN;
    for i in visible_order(t) {
        let n = t.get(i);
        if !fills_window(&n.bounds, &window) {
            continue;
        }
        let hint = rule.hint_matches(n.view_id.as_deref());
        if !hint && !rule.generic_fallback {
            continue;
        }
        if !is_pager_like(n) || is_horizontal_only(n) {
            continue;
        }
        let list = list_node(t, i);
        if max_child_fill_pct(t, list) < 95 {
            continue;
        }
        let m = Match {
            index: i,
            id: n.id,
            window_id: t.window_id,
            bounds: n.bounds,
            by_hint: hint,
            class: n.class.clone(),
            view_id: n.view_id.clone(),
            list_id: t.get(list).id,
            ancestors: t.ancestors(i, PARENT_STEPS),
            description: n.describe(),
        };
        if hint && hinted.is_none() {
            hinted = Some(m.clone());
        }
        let score = n.depth * 10 + if t.get(list).child_count >= 2 { 100 } else { 0 };
        if score > best_score {
            best_score = score;
            best = Some(m);
        }
    }
    hinted.or(best)
}

/// The page state of a held pager. `t` is a dump rooted at the pager.
pub fn snapshot(t: &Tree) -> Option<Snapshot> {
    if !t.root().visible() {
        return None;
    }
    let list = list_node(t, 0);
    let lb = t.get(list).bounds;
    if lb.h() <= 0 {
        return None;
    }
    let mut visible: Vec<(usize, i32, i32)> = Vec::new();
    for &c in &t.get(list).children {
        if let Some(r) = t.get(c).bounds.intersect(&lb) {
            if r.h() > 0 {
                visible.push((c, r.h(), r.t));
            }
        }
    }
    if visible.is_empty() {
        return None;
    }
    let best = *visible.iter().max_by_key(|v| v.1).unwrap();
    if (best.1 as f32) < lb.h() as f32 * 0.85 {
        let mut two: Vec<_> = visible.iter().filter(|v| v.1 as f32 >= lb.h() as f32 * 0.10).collect();
        two.sort_by_key(|v| v.2);
        return if two.len() >= 2 {
            Some(Snapshot::MidSwipe { upper: t.get(two[0].0).id, lower: t.get(two[two.len() - 1].0).id })
        } else {
            None
        };
    }
    let page = best.0;
    let mut sig = vec![page];
    let mut level = page;
    for _ in 0..SIGNATURE_DEPTH - 1 {
        let lvb = t.get(level).bounds;
        if lvb.h() <= 0 {
            break;
        }
        let mut inner = None;
        let mut inner_h = 0;
        for &c in &t.get(level).children {
            if let Some(r) = t.get(c).bounds.intersect(&lvb) {
                if r.h() > inner_h {
                    inner_h = r.h();
                    inner = Some(c);
                }
            }
        }
        let Some(next) = inner else { break };
        if (inner_h as f32) < lvb.h() as f32 * 0.85 {
            break;
        }
        sig.push(next);
        level = next;
    }
    let row = Some(t.get(page).item_row).filter(|r| *r >= 0 && t.get(page).has(F_ITEM));
    let described = sig.iter().map(|&i| t.get(i).describe()).collect::<Vec<_>>().join(" > ");
    Some(Snapshot::Settled { signature: sig.iter().map(|&i| t.get(i).id).collect(), row, described })
}

/// Clickable items in a row along the bottom 12 % of the window (bottom navigation). -1 when unreadable.
pub fn bottom_nav_items(t: &Tree) -> i32 {
    let w = t.root().bounds;
    if w.is_empty() {
        return -1;
    }
    let band = w.b - (w.h() as f32 * 0.12) as i32;
    let mut centres = std::collections::HashSet::new();
    for i in visible_order(t) {
        let n = t.get(i);
        let b = n.bounds;
        if n.has(F_CLICKABLE) && b.t >= band && b.h() >= 1 && b.h() <= w.h() / 8 && b.w() < w.w() / 3 {
            centres.insert(b.cx() * 10 / w.w().max(1));
        }
    }
    centres.len() as i32
}

/// Largest containers for the diagnostic log. Structure only, no text.
pub fn describe_candidates(t: &Tree) -> String {
    let w = t.root().bounds;
    if w.is_empty() {
        return "window has no bounds".into();
    }
    let mut rows: Vec<(i64, String)> = Vec::new();
    for i in visible_order(t) {
        let n = t.get(i);
        let b = n.bounds;
        if (b.h() as f32) < w.h() as f32 * 0.5 || n.child_count == 0 {
            continue;
        }
        let mut dirs = String::new();
        if n.flags & (A_SCROLL_UP | A_SCROLL_DOWN) != 0 {
            dirs.push('V');
        }
        if n.flags & (A_SCROLL_LEFT | A_SCROLL_RIGHT) != 0 {
            dirs.push('H');
        }
        if n.has(A_SCROLL_FORWARD) {
            dirs.push('F');
        }
        if n.has(A_SCROLL_BACKWARD) {
            dirs.push('B');
        }
        if n.has(F_SCROLLABLE) {
            dirs.push('s');
        }
        let ci = if n.has(F_COLLECTION) { format!(" rows={} cols={}", n.rows, n.cols) } else { String::new() };
        let id = n.id_entry().map(|e| format!(" #{e}")).unwrap_or_default();
        rows.push((
            b.w() as i64 * b.h() as i64,
            format!(
                "{}{} h={}% w={}% child={}% dirs={}{}",
                n.short_class(),
                id,
                b.h() * 100 / w.h(),
                b.w() * 100 / w.w().max(1),
                max_child_fill_pct(t, list_node(t, i)),
                dirs,
                ci
            ),
        ));
    }
    rows.sort_by(|a, b| b.0.cmp(&a.0));
    let s = rows.into_iter().take(6).map(|r| r.1).collect::<Vec<_>>().join(" | ");
    if s.is_empty() { "no large containers".into() } else { s }
}

/// What the shim tells us about a scroll event's source node.
#[derive(Clone, Debug, Default)]
pub struct SourceInfo {
    pub id: Option<NodeId>,
    pub bounds: Rect,
    /// Ancestors of the source, nearest first (up to PARENT_STEPS).
    pub ancestors: Vec<NodeId>,
    pub description: String,
}

pub fn same_size(src: &SourceInfo, m: &Match) -> bool {
    src.id.is_some()
        && src.bounds.h() as f32 >= m.bounds.h() as f32 * 0.8
        && src.bounds.w() as f32 >= m.bounds.w() as f32 * 0.9
}

pub fn scroll_relation(src: &SourceInfo, m: &Match) -> Relation {
    let Some(id) = src.id else { return Relation::Unrelated };
    if id == m.id {
        return Relation::Pager;
    }
    if id == m.list_id {
        return Relation::PagerList;
    }
    if src.ancestors.iter().take(PARENT_STEPS).any(|a| *a == m.id) {
        return Relation::InsidePager;
    }
    if m.ancestors.iter().take(PARENT_STEPS).any(|a| *a == id) {
        return Relation::AroundPager;
    }
    if same_size(src, m) { Relation::SizeOnly } else { Relation::Unrelated }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::logic::rules::Rules;

    /// A Reels-like window: root > frame > ViewPager2 > RecyclerView > pages, plus a bottom bar.
    pub fn reels_window(page_ids: &[i32], offset: i32) -> Tree {
        let mut b = TreeBuilder::new(5);
        let root = b.add(None, 1, 0, Rect::new(0, 0, 1080, 2400), "android.widget.FrameLayout", None);
        let pager = b.add(Some(root), 10, 0, Rect::new(0, 0, 1080, 2400), "androidx.viewpager2.widget.ViewPager2", Some("com.instagram.android:id/clips_viewer_pager"));
        let list = b.add(Some(pager), 11, F_SCROLLABLE | A_SCROLL_FORWARD, Rect::new(0, 0, 1080, 2400), "androidx.recyclerview.widget.RecyclerView", None);
        for (i, id) in page_ids.iter().enumerate() {
            let top = i as i32 * 2400 - offset;
            let p = b.add(Some(list), *id, 0, Rect::new(0, top, 1080, top + 2400), "android.widget.FrameLayout", None);
            b.add(Some(p), id * 100, 0, Rect::new(0, top, 1080, top + 2400), "android.view.View", None);
        }
        for k in 0..5 {
            b.add(Some(root), 900 + k, F_CLICKABLE, Rect::new(k * 216, 2250, k * 216 + 200, 2400), "android.widget.FrameLayout", None);
        }
        b.tree
    }

    pub fn subtree(t: &Tree, at: usize) -> Tree {
        // Re-root at `at` (what the shim's held dump sends).
        let mut map = std::collections::HashMap::new();
        let mut out = TreeBuilder::new(t.window_id);
        let mut queue = std::collections::VecDeque::from([at]);
        while let Some(i) = queue.pop_front() {
            let n = t.get(i);
            let parent = n.parent.and_then(|p| map.get(&p).copied());
            let idx = out.add(parent, n.id, n.flags, n.bounds, &n.class, n.view_id.as_deref());
            map.insert(i, idx);
            queue.extend(n.children.iter().copied());
        }
        out.tree
    }

    #[test]
    fn finds_reels_pager_and_reads_pages() {
        let rules = Rules::bundled();
        let rule = rules.for_package("com.instagram.android").unwrap();
        let t = reels_window(&[20, 21], 0);
        let m = find(&t, rule).expect("pager");
        assert!(m.by_hint);
        assert_eq!(m.id, 10);
        assert_eq!(m.list_id, 11);
        assert_eq!(bottom_nav_items(&t), 5);
        let snap = snapshot(&subtree(&t, m.index)).unwrap();
        match snap {
            Snapshot::Settled { signature, .. } => assert_eq!(signature, vec![20, 2000]),
            _ => panic!(),
        }
        let mid = snapshot(&subtree(&reels_window(&[20, 21], 1200), m.index)).unwrap();
        assert_eq!(mid, Snapshot::MidSwipe { upper: 20, lower: 21 });
    }

    #[test]
    fn home_feed_is_not_a_surface() {
        let mut b = TreeBuilder::new(1);
        let root = b.add(None, 1, 0, Rect::new(0, 0, 1080, 2400), "FrameLayout", None);
        let list = b.add(Some(root), 2, F_SCROLLABLE | A_SCROLL_DOWN, Rect::new(0, 0, 1080, 2400), "RecyclerView", Some("x:id/feed"));
        b.add(Some(list), 3, 0, Rect::new(0, 0, 1080, 900), "View", None);
        b.add(Some(list), 4, 0, Rect::new(0, 900, 1080, 1800), "View", None);
        let rules = Rules::bundled();
        assert!(find(&b.tree, rules.for_package("com.instagram.android").unwrap()).is_none());
        assert!(describe_candidates(&b.tree).contains("RecyclerView #feed"));
    }

    #[test]
    fn relations() {
        let rules = Rules::bundled();
        let t = reels_window(&[20], 0);
        let m = find(&t, rules.for_package("com.instagram.android").unwrap()).unwrap();
        let src = |id, anc: Vec<i32>, h| SourceInfo { id: Some(id), bounds: Rect::new(0, 0, 1080, h), ancestors: anc, description: String::new() };
        assert_eq!(scroll_relation(&src(10, vec![], 2400), &m), Relation::Pager);
        assert_eq!(scroll_relation(&src(11, vec![10], 2400), &m), Relation::PagerList);
        assert_eq!(scroll_relation(&src(55, vec![20, 11, 10], 300), &m), Relation::InsidePager);
        assert_eq!(scroll_relation(&src(1, vec![], 2400), &m), Relation::AroundPager);
        assert_eq!(scroll_relation(&src(77, vec![], 300), &m), Relation::Unrelated);
        assert_eq!(scroll_relation(&SourceInfo::default(), &m), Relation::Unrelated);
    }
}
