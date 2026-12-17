use std::collections::{HashMap, HashSet, VecDeque};

use neurovault_core::{EdgeKind, GraphNode, KnowledgeGraphSnapshot, NodeKind, VerificationStatus};
use uuid::Uuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ColorMode {
    #[default]
    Status,
    Type,
    Tag,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GraphFilter {
    pub search: String,
    pub tag: Option<String>,
    pub source: Option<String>,
    pub status: Option<VerificationStatus>,
    pub local_focus: Option<Uuid>,
    pub local_depth: usize,
    pub orphans_only: bool,
}

#[derive(Debug, Clone)]
pub struct LayoutNode {
    pub node: GraphNode,
    pub x: f64,
    pub y: f64,
    pub vx: f64,
    pub vy: f64,
    pub radius: f64,
    pub pinned: bool,
    pub visible: bool,
}

#[derive(Debug, Clone, Copy)]
pub struct GraphViewport {
    pub pan_x: f64,
    pub pan_y: f64,
    pub zoom: f64,
    pub width: f64,
    pub height: f64,
}

impl Default for GraphViewport {
    fn default() -> Self {
        Self {
            pan_x: 0.0,
            pan_y: 0.0,
            zoom: 1.0,
            width: 960.0,
            height: 640.0,
        }
    }
}

impl GraphViewport {
    pub fn screen_to_world(&self, sx: f64, sy: f64) -> (f64, f64) {
        let wx = (sx - self.width * 0.5) / self.zoom - self.pan_x;
        let wy = (sy - self.height * 0.5) / self.zoom - self.pan_y;
        (wx, wy)
    }

    pub fn world_to_screen(&self, wx: f64, wy: f64) -> (f64, f64) {
        let sx = (wx + self.pan_x) * self.zoom + self.width * 0.5;
        let sy = (wy + self.pan_y) * self.zoom + self.height * 0.5;
        (sx, sy)
    }

    pub fn zoom_at(&mut self, sx: f64, sy: f64, factor: f64) {
        let (wx_before, wy_before) = self.screen_to_world(sx, sy);
        self.zoom = (self.zoom * factor).clamp(0.18, 4.5);
        self.pan_x = (sx - self.width * 0.5) / self.zoom - wx_before;
        self.pan_y = (sy - self.height * 0.5) / self.zoom - wy_before;
    }
}

// ---------------------------------------------------------------------------
// Spatial Hash Grid for O(1) Hit-Testing across thousands of nodes
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub struct SpatialGrid {
    cell_size: f64,
    cells: HashMap<(i32, i32), Vec<usize>>,
}

impl SpatialGrid {
    pub fn new(cell_size: f64) -> Self {
        Self {
            cell_size: cell_size.max(8.0),
            cells: HashMap::new(),
        }
    }

    pub fn clear(&mut self) {
        self.cells.clear();
    }

    fn cell_coords(&self, x: f64, y: f64) -> (i32, i32) {
        (
            (x / self.cell_size).floor() as i32,
            (y / self.cell_size).floor() as i32,
        )
    }

    pub fn rebuild(&mut self, nodes: &[LayoutNode]) {
        self.cells.clear();
        for (idx, n) in nodes.iter().enumerate() {
            if !n.visible {
                continue;
            }
            let key = self.cell_coords(n.x, n.y);
            self.cells.entry(key).or_default().push(idx);
        }
    }

    pub fn hit_test(
        &self,
        nodes: &[LayoutNode],
        wx: f64,
        wy: f64,
        extra_pad: f64,
    ) -> Option<usize> {
        let (cx, cy) = self.cell_coords(wx, wy);
        let mut best: Option<(usize, f64)> = None;
        for dx in -1..=1 {
            for dy in -1..=1 {
                if let Some(bucket) = self.cells.get(&(cx + dx, cy + dy)) {
                    for &idx in bucket {
                        let n = &nodes[idx];
                        if !n.visible {
                            continue;
                        }
                        let dist_sq = (n.x - wx).powi(2) + (n.y - wy).powi(2);
                        let hit_r = n.radius + extra_pad;
                        if dist_sq <= hit_r * hit_r {
                            match best {
                                None => best = Some((idx, dist_sq)),
                                Some((_, prev)) if dist_sq < prev => best = Some((idx, dist_sq)),
                                _ => {}
                            }
                        }
                    }
                }
            }
        }
        best.map(|(idx, _)| idx)
    }
}

// ---------------------------------------------------------------------------
// Barnes-Hut Quadtree for O(N log N) N-body Repulsion
// ---------------------------------------------------------------------------

struct QuadNode {
    cx: f64,
    cy: f64,
    half: f64,
    mass: f64,
    com_x: f64,
    com_y: f64,
    body: Option<(f64, f64)>,
    children: Option<Box<[Option<QuadNode>; 4]>>,
}

impl QuadNode {
    fn new(cx: f64, cy: f64, half: f64) -> Self {
        Self {
            cx,
            cy,
            half,
            mass: 0.0,
            com_x: 0.0,
            com_y: 0.0,
            body: None,
            children: None,
        }
    }

    fn quadrant(&self, x: f64, y: f64) -> usize {
        let right = usize::from(x >= self.cx);
        let bottom = usize::from(y >= self.cy);
        (bottom << 1) | right
    }

    fn insert(&mut self, x: f64, y: f64, depth: u8) {
        if self.mass == 0.0 {
            self.mass = 1.0;
            self.com_x = x;
            self.com_y = y;
            self.body = Some((x, y));
            return;
        }

        let new_mass = self.mass + 1.0;
        self.com_x = (self.com_x * self.mass + x) / new_mass;
        self.com_y = (self.com_y * self.mass + y) / new_mass;
        self.mass = new_mass;

        if depth >= 14 || self.half < 0.5 {
            return;
        }

        if self.children.is_none() {
            self.children = Some(Box::new([None, None, None, None]));
            if let Some((bx, by)) = self.body.take() {
                self.insert_into_child(bx, by, depth + 1);
            }
        }
        self.insert_into_child(x, y, depth + 1);
    }

    fn insert_into_child(&mut self, x: f64, y: f64, depth: u8) {
        let q = self.quadrant(x, y);
        let child_half = self.half * 0.5;
        let offset_x = if (q & 1) == 1 {
            child_half
        } else {
            -child_half
        };
        let offset_y = if (q & 2) == 2 {
            child_half
        } else {
            -child_half
        };
        if let Some(children) = self.children.as_mut() {
            let slot = &mut children[q];
            if slot.is_none() {
                *slot = Some(QuadNode::new(
                    self.cx + offset_x,
                    self.cy + offset_y,
                    child_half,
                ));
            }
            if let Some(child) = slot.as_mut() {
                child.insert(x, y, depth);
            }
        }
    }

    fn compute_repulsion(&self, x: f64, y: f64, theta: f64, strength: f64) -> (f64, f64) {
        if self.mass == 0.0 {
            return (0.0, 0.0);
        }
        let dx = x - self.com_x;
        let dy = y - self.com_y;
        let dist_sq = dx * dx + dy * dy + 16.0;
        let dist = dist_sq.sqrt();

        if self.children.is_none() || (self.half * 2.0) / dist < theta {
            let force = (strength * self.mass) / dist_sq;
            return ((dx / dist) * force, (dy / dist) * force);
        }

        let mut fx = 0.0;
        let mut fy = 0.0;
        if let Some(children) = self.children.as_ref() {
            for child in children.iter().flatten() {
                let (cfx, cfy) = child.compute_repulsion(x, y, theta, strength);
                fx += cfx;
                fy += cfy;
            }
        }
        (fx, fy)
    }
}

// ---------------------------------------------------------------------------
// ForceGraphEngine
// ---------------------------------------------------------------------------

pub struct ForceGraphEngine {
    pub nodes: Vec<LayoutNode>,
    pub edges: Vec<(usize, usize, EdgeKind, f64, String)>,
    pub id_to_index: HashMap<Uuid, usize>,
    pub adjacency: Vec<Vec<usize>>,
    pub spatial: SpatialGrid,
    pub viewport: GraphViewport,
    pub hovered: Option<usize>,
    pub selected: Option<usize>,
    pub dragged: Option<usize>,
    pub alpha: f64,
    pub repulsion: f64,
    pub link_distance: f64,
    pub gravity: f64,
}

impl Default for ForceGraphEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl ForceGraphEngine {
    pub fn new() -> Self {
        Self {
            nodes: Vec::new(),
            edges: Vec::new(),
            id_to_index: HashMap::new(),
            adjacency: Vec::new(),
            spatial: SpatialGrid::new(48.0),
            viewport: GraphViewport::default(),
            hovered: None,
            selected: None,
            dragged: None,
            alpha: 1.0,
            repulsion: 3000.0,
            link_distance: 128.0,
            gravity: 0.024,
        }
    }

    pub fn load_snapshot(&mut self, snapshot: &KnowledgeGraphSnapshot) {
        let mut prev_pos: HashMap<Uuid, (f64, f64)> = HashMap::new();
        for n in &self.nodes {
            prev_pos.insert(n.node.id, (n.x, n.y));
        }

        self.nodes.clear();
        self.edges.clear();
        self.id_to_index.clear();

        let count = snapshot.nodes.len().max(1);
        let spread = (count as f64).sqrt() * 58.0;

        for (i, node) in snapshot.nodes.iter().enumerate() {
            let (x, y) = prev_pos.get(&node.id).copied().unwrap_or_else(|| {
                // Golden-angle spiral initialization for instant balanced spacing
                let angle = (i as f64) * 2.399_963_229_728_653;
                let r = ((i as f64 + 1.0) / count as f64).sqrt() * spread;
                (r * angle.cos(), r * angle.sin())
            });
            let radius = (5.5 + (node.degree as f64).sqrt() * 2.8).clamp(6.0, 19.0);
            self.id_to_index.insert(node.id, i);
            self.nodes.push(LayoutNode {
                node: node.clone(),
                x,
                y,
                vx: 0.0,
                vy: 0.0,
                radius,
                pinned: false,
                visible: true,
            });
        }

        self.adjacency = vec![Vec::new(); self.nodes.len()];
        for edge in &snapshot.edges {
            if let (Some(&s), Some(&t)) = (
                self.id_to_index.get(&edge.source_id),
                self.id_to_index.get(&edge.target_id),
            ) {
                if s != t {
                    self.edges.push((
                        s,
                        t,
                        edge.kind,
                        f64::from(edge.weight),
                        edge.relation.clone(),
                    ));
                    self.adjacency[s].push(t);
                    self.adjacency[t].push(s);
                }
            }
        }

        self.alpha = 1.0;
        self.spatial.rebuild(&self.nodes);
    }

    pub fn apply_filter(&mut self, filter: &GraphFilter) {
        let local_set: Option<HashSet<usize>> = filter.local_focus.and_then(|focus_id| {
            let start = *self.id_to_index.get(&focus_id)?;
            let depth = filter.local_depth.clamp(1, 3);
            let mut visited = HashSet::new();
            let mut queue = VecDeque::new();
            visited.insert(start);
            queue.push_back((start, 0usize));
            while let Some((curr, d)) = queue.pop_front() {
                if d >= depth {
                    continue;
                }
                for &next in &self.adjacency[curr] {
                    if visited.insert(next) {
                        queue.push_back((next, d + 1));
                    }
                }
            }
            Some(visited)
        });

        let search_q = filter.search.trim().to_ascii_lowercase();
        let tag_q = filter.tag.as_deref().map(str::to_ascii_lowercase);
        let src_q = filter.source.as_deref().map(str::to_ascii_lowercase);

        for (idx, item) in self.nodes.iter_mut().enumerate() {
            let mut ok = true;
            if let Some(ref allowed) = local_set {
                if !allowed.contains(&idx) {
                    ok = false;
                }
            }
            if ok && !search_q.is_empty() {
                let in_label = item.node.label.to_ascii_lowercase().contains(&search_q);
                let in_tags = item
                    .node
                    .tags
                    .iter()
                    .any(|t| t.to_ascii_lowercase().contains(&search_q));
                let in_summary = item
                    .node
                    .summary
                    .as_deref()
                    .map(|s| s.to_ascii_lowercase().contains(&search_q))
                    .unwrap_or(false);
                if !(in_label || in_tags || in_summary) {
                    ok = false;
                }
            }
            if ok {
                if let Some(ref tag) = tag_q {
                    if !item
                        .node
                        .tags
                        .iter()
                        .any(|t| t.to_ascii_lowercase() == *tag)
                    {
                        ok = false;
                    }
                }
            }
            if ok {
                if let Some(ref src) = src_q {
                    let matches = item
                        .node
                        .source_label
                        .as_deref()
                        .map(|s| s.to_ascii_lowercase().contains(src))
                        .unwrap_or(false);
                    if !matches {
                        ok = false;
                    }
                }
            }
            if ok {
                if let Some(status) = filter.status {
                    if item.node.verification_status != status {
                        ok = false;
                    }
                }
            }
            if ok && filter.orphans_only && item.node.degree > 0 {
                ok = false;
            }
            item.visible = ok;
        }
        self.spatial.rebuild(&self.nodes);
    }

    pub fn reheat(&mut self) {
        self.alpha = 0.85;
    }

    pub fn set_node_pinned(&mut self, node_id: Uuid, pinned: bool) {
        if let Some(&idx) = self.id_to_index.get(&node_id) {
            self.nodes[idx].pinned = pinned;
        }
    }

    pub fn is_node_pinned(&self, node_id: Uuid) -> bool {
        self.id_to_index
            .get(&node_id)
            .map(|&idx| self.nodes[idx].pinned)
            .unwrap_or(false)
    }

    pub fn focus_node(&mut self, node_id: Uuid) -> Option<GraphNode> {
        let &idx = self.id_to_index.get(&node_id)?;
        self.selected = Some(idx);
        let n = &self.nodes[idx];
        self.viewport.pan_x = -n.x;
        self.viewport.pan_y = -n.y;
        self.viewport.zoom = self.viewport.zoom.max(1.05);
        Some(n.node.clone())
    }

    pub fn step(&mut self) {
        if self.nodes.is_empty() || self.alpha < 0.004 {
            return;
        }

        // Compute bounds for Barnes-Hut quadtree
        let mut min_x = f64::MAX;
        let mut max_x = f64::MIN;
        let mut min_y = f64::MAX;
        let mut max_y = f64::MIN;
        let mut visible_count = 0usize;

        for n in &self.nodes {
            if !n.visible {
                continue;
            }
            visible_count += 1;
            min_x = min_x.min(n.x);
            max_x = max_x.max(n.x);
            min_y = min_y.min(n.y);
            max_y = max_y.max(n.y);
        }

        if visible_count == 0 {
            return;
        }

        let span = ((max_x - min_x).max(max_y - min_y) * 0.55).max(120.0);
        let cx = (min_x + max_x) * 0.5;
        let cy = (min_y + max_y) * 0.5;

        let mut tree = QuadNode::new(cx, cy, span);
        for n in &self.nodes {
            if n.visible {
                tree.insert(n.x, n.y, 0);
            }
        }

        let mut fx = vec![0.0; self.nodes.len()];
        let mut fy = vec![0.0; self.nodes.len()];

        // 1. Barnes-Hut O(N log N) repulsion + soft gravity to center
        for (i, n) in self.nodes.iter().enumerate() {
            if !n.visible {
                continue;
            }
            let (rx, ry) = tree.compute_repulsion(n.x, n.y, 0.72, self.repulsion);
            fx[i] += rx - n.x * self.gravity;
            fy[i] += ry - n.y * self.gravity;
        }

        // 2. Spring attraction along edges
        for &(s, t, _, weight, _) in &self.edges {
            if !self.nodes[s].visible || !self.nodes[t].visible {
                continue;
            }
            let dx = self.nodes[t].x - self.nodes[s].x;
            let dy = self.nodes[t].y - self.nodes[s].y;
            let dist = (dx * dx + dy * dy).sqrt().max(1.0);
            let target_len = self.link_distance / weight.clamp(0.5, 1.8).sqrt();
            let k = 0.042 * weight.clamp(0.5, 1.6);
            let force = (dist - target_len) * k;
            let ux = dx / dist;
            let uy = dy / dist;

            fx[s] += ux * force;
            fy[s] += uy * force;
            fx[t] -= ux * force;
            fy[t] -= uy * force;
        }

        // 3. Velocity integration with damping
        let damping = 0.82;
        let step_scale = self.alpha.clamp(0.08, 1.0);
        for (i, n) in self.nodes.iter_mut().enumerate() {
            if !n.visible || n.pinned || self.dragged == Some(i) {
                n.vx = 0.0;
                n.vy = 0.0;
                continue;
            }
            n.vx = (n.vx + fx[i] * 0.25 * step_scale) * damping;
            n.vy = (n.vy + fy[i] * 0.25 * step_scale) * damping;

            let speed = (n.vx * n.vx + n.vy * n.vy).sqrt();
            if speed > 24.0 {
                n.vx = (n.vx / speed) * 24.0;
                n.vy = (n.vy / speed) * 24.0;
            }

            n.x += n.vx;
            n.y += n.vy;
        }

        self.alpha *= 0.992;
        self.spatial.rebuild(&self.nodes);
    }

    pub fn hit_test_screen(&self, sx: f64, sy: f64) -> Option<usize> {
        let (wx, wy) = self.viewport.screen_to_world(sx, sy);
        let pad = (6.0 / self.viewport.zoom).clamp(3.0, 14.0);
        self.spatial.hit_test(&self.nodes, wx, wy, pad)
    }

    pub fn fit_to_view(&mut self) {
        let mut min_x = f64::MAX;
        let mut max_x = f64::MIN;
        let mut min_y = f64::MAX;
        let mut max_y = f64::MIN;
        let mut any = false;
        for n in &self.nodes {
            if n.visible {
                any = true;
                min_x = min_x.min(n.x);
                max_x = max_x.max(n.x);
                min_y = min_y.min(n.y);
                max_y = max_y.max(n.y);
            }
        }
        if !any {
            return;
        }
        let bw = (max_x - min_x).max(180.0) + 210.0;
        let bh = (max_y - min_y).max(180.0) + 190.0;
        let zx = self.viewport.width / bw;
        let zy = self.viewport.height / bh;
        self.viewport.zoom = zx.min(zy).clamp(0.28, 1.38);
        self.viewport.pan_x = -(min_x + max_x) * 0.5;
        self.viewport.pan_y = -(min_y + max_y) * 0.5;
    }

    pub fn neighbor_set(&self, index: usize) -> HashSet<usize> {
        let mut set = HashSet::new();
        set.insert(index);
        if let Some(adj) = self.adjacency.get(index) {
            for &n in adj {
                set.insert(n);
            }
        }
        set
    }

    pub fn node_color(node: &GraphNode, mode: ColorMode, dark: bool) -> &'static str {
        match mode {
            ColorMode::Status => match node.verification_status {
                VerificationStatus::Verified => "#10B981", // Emerald
                VerificationStatus::Disputed => "#F59E0B", // Amber
                VerificationStatus::Unchecked => {
                    if dark {
                        "#94A3B8"
                    } else {
                        "#64748B"
                    }
                }
            },
            ColorMode::Type => match node.kind {
                NodeKind::Note => "#4F8BFF",    // Sapphire
                NodeKind::Concept => "#8B7CFF", // Indigo-violet
                NodeKind::Source => "#EA5833",  // Phoenix ember
            },
            ColorMode::Tag => {
                let first = node.tags.first().map(String::as_str).unwrap_or("");
                let palette = [
                    "#4F8BFF", "#10B981", "#8B7CFF", "#F59E0B", "#EA5833", "#06B6D4", "#EC4899",
                ];
                let hash = first.bytes().fold(0usize, |acc, b| {
                    acc.wrapping_mul(31).wrapping_add(b as usize)
                });
                palette[hash % palette.len()]
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use neurovault_core::GraphEdge;
    use std::time::Instant;

    fn make_synthetic_snapshot(n: usize) -> KnowledgeGraphSnapshot {
        let uid = Uuid::new_v4();
        let nodes: Vec<GraphNode> = (0..n)
            .map(|i| GraphNode {
                id: Uuid::from_u128(i as u128 + 1),
                user_id: uid,
                knowledge_item_id: None,
                label: format!("Node {i}"),
                kind: NodeKind::Note,
                tags: vec!["rust".into()],
                source_label: None,
                verification_status: VerificationStatus::Unchecked,
                degree: 2,
                summary: None,
            })
            .collect();
        let edges: Vec<GraphEdge> = (1..n)
            .map(|i| GraphEdge {
                id: Uuid::new_v4(),
                user_id: uid,
                source_id: nodes[i].id,
                target_id: nodes[i / 2].id,
                relation: "links".into(),
                kind: EdgeKind::Wikilink,
                weight: 1.0,
            })
            .collect();
        KnowledgeGraphSnapshot { nodes, edges }
    }

    #[test]
    fn spatial_hit_test_finds_exact_node() {
        let snap = make_synthetic_snapshot(24);
        let mut engine = ForceGraphEngine::new();
        engine.load_snapshot(&snap);
        engine.step();
        let target_x = engine.nodes[5].x;
        let target_y = engine.nodes[5].y;
        let (sx, sy) = engine.viewport.world_to_screen(target_x, target_y);
        assert_eq!(engine.hit_test_screen(sx, sy), Some(5));
    }

    #[test]
    fn barnes_hut_handles_2000_nodes_smoothly() {
        let snap = make_synthetic_snapshot(2000);
        let mut engine = ForceGraphEngine::new();
        engine.load_snapshot(&snap);
        let start = Instant::now();
        engine.step();
        let elapsed = start.elapsed();
        assert!(
            elapsed.as_millis() < 250,
            "Single Barnes-Hut step for 2000 nodes took {}ms",
            elapsed.as_millis()
        );
    }
}
