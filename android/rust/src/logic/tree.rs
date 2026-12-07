//! A flat, structure-only copy of an accessibility node tree.
//!
//! The Android layer (a thin Kotlin shim, because only Java code can hold
//! `AccessibilityNodeInfo`) walks the window breadth-first and sends one line
//! per node: identity, parent, bounds, class, view id, scroll actions and
//! collection positions. **No text and no content descriptions** are ever
//! part of it. All decisions about the structure are made here in Rust.
//!
//! Line format (tab separated):
//! `hash parent depth flags left top right bottom child_count rows cols item_row class view_id`

pub const F_VISIBLE: u32 = 1;
pub const F_CLICKABLE: u32 = 2;
pub const F_SCROLLABLE: u32 = 4;
pub const A_SCROLL_UP: u32 = 8;
pub const A_SCROLL_DOWN: u32 = 16;
pub const A_SCROLL_LEFT: u32 = 32;
pub const A_SCROLL_RIGHT: u32 = 64;
pub const A_SCROLL_FORWARD: u32 = 128;
pub const A_SCROLL_BACKWARD: u32 = 256;
pub const A_PAGE_UP: u32 = 512;
pub const A_PAGE_DOWN: u32 = 1024;
pub const A_PAGE_LEFT: u32 = 2048;
pub const A_PAGE_RIGHT: u32 = 4096;
pub const F_COLLECTION: u32 = 8192;
pub const F_ITEM: u32 = 16384;

pub const VERTICAL: u32 = A_SCROLL_UP | A_SCROLL_DOWN | A_PAGE_UP | A_PAGE_DOWN;
pub const HORIZONTAL: u32 = A_SCROLL_LEFT | A_SCROLL_RIGHT | A_PAGE_LEFT | A_PAGE_RIGHT;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rect {
    pub l: i32,
    pub t: i32,
    pub r: i32,
    pub b: i32,
}

impl Rect {
    pub fn new(l: i32, t: i32, r: i32, b: i32) -> Self {
        Rect { l, t, r, b }
    }
    pub fn w(&self) -> i32 {
        self.r - self.l
    }
    pub fn h(&self) -> i32 {
        self.b - self.t
    }
    pub fn is_empty(&self) -> bool {
        self.w() <= 0 || self.h() <= 0
    }
    pub fn cx(&self) -> i32 {
        (self.l + self.r) / 2
    }
    /// Like `android.graphics.Rect.intersect`: None when they do not overlap.
    pub fn intersect(&self, o: &Rect) -> Option<Rect> {
        let r = Rect::new(self.l.max(o.l), self.t.max(o.t), self.r.min(o.r), self.b.min(o.b));
        if r.l < r.r && r.t < r.b { Some(r) } else { None }
    }
}

/// Identity of an on-screen node: `AccessibilityNodeInfo.hashCode()`, which
/// is derived from the view id and window id, so it is the same across probes.
pub type NodeId = i32;

#[derive(Clone, Debug, Default)]
pub struct Node {
    pub id: NodeId,
    pub parent: Option<usize>,
    pub depth: i32,
    pub flags: u32,
    pub bounds: Rect,
    pub child_count: i32,
    pub rows: i32,
    pub cols: i32,
    pub item_row: i32,
    pub class: String,
    pub view_id: Option<String>,
    pub children: Vec<usize>,
}

impl Node {
    pub fn has(&self, f: u32) -> bool {
        self.flags & f != 0
    }
    pub fn visible(&self) -> bool {
        self.has(F_VISIBLE)
    }
    pub fn short_class(&self) -> &str {
        self.class.rsplit('.').next().unwrap_or("?")
    }
    pub fn id_entry(&self) -> Option<&str> {
        self.view_id.as_deref().map(|v| v.split_once(":id/").map_or(v, |(_, e)| e))
    }
    /// Class and view-id entry for diagnostics. Never text.
    pub fn describe(&self) -> String {
        let mut s = self.short_class().to_string();
        if let Some(e) = self.id_entry() {
            s.push_str(" #");
            s.push_str(e);
        }
        s.push_str(&format!(" @{:x}", self.id as u32));
        s
    }
    pub fn is_listish(&self) -> bool {
        self.has(F_SCROLLABLE)
            || self.has(F_COLLECTION)
            || self.class.contains("RecyclerView")
            || self.class.contains("ViewPager")
    }
}

#[derive(Clone, Debug, Default)]
pub struct Tree {
    pub window_id: i32,
    pub nodes: Vec<Node>,
}

impl Tree {
    /// First line: window id. Then one node per line.
    pub fn parse(text: &str) -> Option<Tree> {
        let mut lines = text.lines();
        let window_id = lines.next()?.trim().parse().ok()?;
        let mut nodes: Vec<Node> = Vec::new();
        for line in lines {
            if line.is_empty() {
                continue;
            }
            let f: Vec<&str> = line.split('\t').collect();
            if f.len() < 13 {
                continue;
            }
            let int = |i: usize| f[i].parse::<i64>().unwrap_or(-1);
            let parent = int(1);
            let idx = nodes.len();
            let parent = if parent >= 0 && (parent as usize) < idx { Some(parent as usize) } else { None };
            let view_id = f.get(13).map(|s| s.to_string()).filter(|s| !s.is_empty());
            nodes.push(Node {
                id: int(0) as i32,
                parent,
                depth: int(2) as i32,
                flags: int(3) as u32,
                bounds: Rect::new(int(4) as i32, int(5) as i32, int(6) as i32, int(7) as i32),
                child_count: int(8) as i32,
                rows: int(9) as i32,
                cols: int(10) as i32,
                item_row: int(11) as i32,
                class: f[12].to_string(),
                view_id,
                children: Vec::new(),
            });
            if let Some(p) = parent {
                nodes[p].children.push(idx);
            }
        }
        if nodes.is_empty() {
            return None;
        }
        Some(Tree { window_id, nodes })
    }

    pub fn root(&self) -> &Node {
        &self.nodes[0]
    }

    pub fn get(&self, i: usize) -> &Node {
        &self.nodes[i]
    }

    /// Identities of the ancestors of node `i`, nearest first.
    pub fn ancestors(&self, i: usize, limit: usize) -> Vec<NodeId> {
        let mut out = Vec::new();
        let mut p = self.nodes[i].parent;
        while let Some(pi) = p {
            if out.len() >= limit {
                break;
            }
            out.push(self.nodes[pi].id);
            p = self.nodes[pi].parent;
        }
        out
    }

    /// Test helper / encoder (the inverse of `parse`).
    pub fn encode(&self) -> String {
        let mut s = format!("{}\n", self.window_id);
        for n in &self.nodes {
            s.push_str(&format!(
                "{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\n",
                n.id,
                n.parent.map_or(-1, |p| p as i64),
                n.depth,
                n.flags,
                n.bounds.l,
                n.bounds.t,
                n.bounds.r,
                n.bounds.b,
                n.child_count,
                n.rows,
                n.cols,
                n.item_row,
                n.class,
                n.view_id.clone().unwrap_or_default()
            ));
        }
        s
    }
}

/// Builds trees in tests.
#[cfg(test)]
pub struct TreeBuilder {
    pub tree: Tree,
}

#[cfg(test)]
impl TreeBuilder {
    pub fn new(window: i32) -> Self {
        TreeBuilder { tree: Tree { window_id: window, nodes: Vec::new() } }
    }
    pub fn add(&mut self, parent: Option<usize>, id: i32, flags: u32, b: Rect, class: &str, view_id: Option<&str>) -> usize {
        let idx = self.tree.nodes.len();
        let depth = parent.map_or(0, |p| self.tree.nodes[p].depth + 1);
        self.tree.nodes.push(Node {
            id,
            parent,
            depth,
            flags: flags | F_VISIBLE,
            bounds: b,
            child_count: 0,
            rows: -1,
            cols: -1,
            item_row: -1,
            class: class.into(),
            view_id: view_id.map(|s| s.to_string()),
            children: vec![],
        });
        if let Some(p) = parent {
            self.tree.nodes[p].children.push(idx);
            self.tree.nodes[p].child_count += 1;
        }
        idx
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encode_parse_roundtrip() {
        let mut b = TreeBuilder::new(7);
        let r = b.add(None, 1, 0, Rect::new(0, 0, 100, 200), "android.widget.FrameLayout", None);
        b.add(Some(r), 2, F_SCROLLABLE, Rect::new(0, 0, 100, 200), "androidx.recyclerview.widget.RecyclerView", Some("pkg:id/clips"));
        let t = Tree::parse(&b.tree.encode()).unwrap();
        assert_eq!(t.window_id, 7);
        assert_eq!(t.nodes[0].children, vec![1]);
        assert_eq!(t.nodes[1].id_entry(), Some("clips"));
        assert!(t.nodes[1].visible());
    }
}
