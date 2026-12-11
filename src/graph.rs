// Turns a spec into a node graph and lays it out in layers.
//
// Nodes: the trigger, one per step, one shared "done" node and a "stop" node
// for every condition whose else-branch ends the run. Layers come from the
// longest path in topological order, the order inside a layer from the parents'
// barycenter (ties go to the main path, so the happy path stays a straight
// spine on the left). Edges that skip layers get a lane to the right of
// whatever they pass.
//
// Coordinates here are grid units (col, layer); the canvas scales them.

use crate::spec::{self, Spec, Target};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NodeKind {
    Trigger,
    Step(usize),
    End,
    /// run stops here when condition `usize` is false
    Stop(usize),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EdgeKind {
    Next,
    True,
    False,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Edge {
    pub from: usize,
    pub to: usize,
    pub kind: EdgeKind,
}

#[derive(Clone, Debug, Default)]
pub struct Graph {
    pub nodes: Vec<NodeKind>,
    pub edges: Vec<Edge>,
}

pub fn build(spec: &Spec) -> Graph {
    let n = spec.steps.len();
    let mut nodes = vec![NodeKind::Trigger];
    nodes.extend((0..n).map(NodeKind::Step));
    nodes.push(NodeKind::End);
    let end = n + 1;
    let at = |t: Target| match t {
        Target::Step(j) => j + 1,
        Target::End => end,
    };
    let mut edges = vec![Edge { from: 0, to: if n > 0 { 1 } else { end }, kind: EdgeKind::Next }];
    for i in 0..n {
        let me = i + 1;
        let next = if i + 1 < n { me + 1 } else { end };
        let s = &spec.steps[i];
        if spec::step_type(s) != "condition" {
            edges.push(Edge { from: me, to: next, kind: EdgeKind::Next });
            continue;
        }
        let f = match spec::else_target(spec, i) {
            // "stop" gets its own little terminal node so the branch is visible
            Ok(Target::End) if s.get("else").and_then(|v| v.as_str()) != Some("end") => {
                nodes.push(NodeKind::Stop(i));
                Some(nodes.len() - 1)
            }
            Ok(t) => Some(at(t)),
            Err(_) => None,
        };
        // backwards jumps are invalid (validation says so), just don't draw them
        let f = f.filter(|&f| f > me);
        if f == Some(next) {
            edges.push(Edge { from: me, to: next, kind: EdgeKind::Next });
        } else {
            edges.push(Edge { from: me, to: next, kind: EdgeKind::True });
            if let Some(f) = f {
                edges.push(Edge { from: me, to: f, kind: EdgeKind::False });
            }
        }
    }
    Graph { nodes, edges }
}

#[derive(Clone, Debug, Default)]
pub struct Layout {
    pub layer: Vec<usize>,
    pub col: Vec<usize>,
    /// one polyline per edge (same order as graph.edges), in grid units
    pub routes: Vec<Vec<[f32; 2]>>,
    pub width: f32,
}

pub fn layout(g: &Graph) -> Layout {
    let n = g.nodes.len();
    // topological order (Kahn); anything left over after a cycle is appended
    let mut indeg = vec![0usize; n];
    for e in &g.edges {
        indeg[e.to] += 1;
    }
    let mut queue: Vec<usize> = (0..n).filter(|&v| indeg[v] == 0).collect();
    let mut order = vec![];
    let mut seen = vec![false; n];
    while let Some(v) = queue.first().copied() {
        queue.remove(0);
        if seen[v] {
            continue;
        }
        seen[v] = true;
        order.push(v);
        for e in g.edges.iter().filter(|e| e.from == v) {
            indeg[e.to] = indeg[e.to].saturating_sub(1);
            if indeg[e.to] == 0 {
                queue.push(e.to);
            }
        }
    }
    order.extend((0..n).filter(|&v| !seen[v]));
    let rank: Vec<usize> = {
        let mut r = vec![0; n];
        for (i, &v) in order.iter().enumerate() {
            r[v] = i;
        }
        r
    };

    // longest path layering, only along forward edges in topological order
    let mut layer = vec![0usize; n];
    for &v in &order {
        for e in g.edges.iter().filter(|e| e.from == v && rank[e.to] > rank[v]) {
            layer[e.to] = layer[e.to].max(layer[v] + 1);
        }
    }
    let layers = layer.iter().max().map_or(0, |m| m + 1);

    // order within layers, top down, by parents' barycenter
    let mut col = vec![0usize; n];
    let side = |v: usize| matches!(g.nodes[v], NodeKind::Stop(_)) as u8;
    for l in 0..layers {
        let mut row: Vec<(f32, u8, usize, usize)> = (0..n)
            .filter(|&v| layer[v] == l)
            .map(|v| {
                let parents: Vec<f32> = g.edges.iter().filter(|e| e.to == v && layer[e.from] < l).map(|e| col[e.from] as f32).collect();
                let bary = if parents.is_empty() { 0.0 } else { parents.iter().sum::<f32>() / parents.len() as f32 };
                (bary, side(v), rank[v], v)
            })
            .collect();
        row.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)).then(a.2.cmp(&b.2)));
        for (i, r) in row.iter().enumerate() {
            col[r.3] = i;
        }
    }

    // routes: neighbours go straight, long edges take a lane on the right
    let mut routes = vec![];
    let mut lanes_used: Vec<(usize, usize, f32)> = vec![];
    let mut width = col.iter().copied().max().unwrap_or(0) as f32;
    for e in &g.edges {
        let (a, b) = ([col[e.from] as f32, layer[e.from] as f32], [col[e.to] as f32, layer[e.to] as f32]);
        let (la, lb) = (layer[e.from], layer[e.to]);
        if lb <= la + 1 {
            routes.push(vec![a, b]);
            continue;
        }
        let widest = (0..n).filter(|&v| layer[v] > la && layer[v] < lb).map(|v| col[v]).max().unwrap_or(0) as f32;
        let mut x = widest.max(a[0]).max(b[0]) + 0.75;
        // don't share a lane with an overlapping long edge
        while lanes_used.iter().any(|&(s, t, lx)| (lx - x).abs() < 0.2 && s < lb && la < t) {
            x += 0.3;
        }
        lanes_used.push((la, lb, x));
        width = width.max(x);
        routes.push(vec![a, [x, a[1] + 0.5], [x, b[1] - 0.5], b]);
    }
    Layout { layer, col, routes, width }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn spec(v: serde_json::Value) -> Spec {
        Spec::from_value(&v).unwrap()
    }

    #[test]
    fn chain_is_a_straight_spine() {
        let s = spec(json!([{"type": "notify", "message": "a"}, {"type": "log", "message": "b"}, {"type": "notify", "message": "c"}]));
        let g = build(&s);
        assert_eq!(g.nodes.len(), 5);
        assert_eq!(g.edges.len(), 4);
        let l = layout(&g);
        assert_eq!(l.layer, vec![0, 1, 2, 3, 4]);
        assert!(l.col.iter().all(|&c| c == 0));
        assert!(l.routes.iter().all(|r| r.len() == 2));
    }

    #[test]
    fn empty_spec() {
        let g = build(&Spec::default());
        assert_eq!(g.nodes, vec![NodeKind::Trigger, NodeKind::End]);
        let l = layout(&g);
        assert_eq!(l.layer, vec![0, 1]);
    }

    #[test]
    fn condition_stop_branches_sideways() {
        let s = spec(json!([
            {"type": "get_secret", "path": "x"},
            {"type": "condition", "if": "a", "else": "stop"},
            {"type": "notify", "message": "b"}
        ]));
        let g = build(&s);
        assert_eq!(g.nodes.last(), Some(&NodeKind::Stop(1)));
        let stop = g.nodes.len() - 1;
        assert!(g.edges.contains(&Edge { from: 2, to: 3, kind: EdgeKind::True }));
        assert!(g.edges.contains(&Edge { from: 2, to: stop, kind: EdgeKind::False }));
        let l = layout(&g);
        // stop sits next to step 2, which stays on the spine
        assert_eq!(l.layer[stop], l.layer[3]);
        assert_eq!(l.col[3], 0);
        assert_eq!(l.col[stop], 1);
    }

    #[test]
    fn skip_edge_takes_a_lane() {
        let s = spec(json!([
            {"type": "condition", "if": "a", "else": {"skip": 2}},
            {"type": "notify", "message": "b"},
            {"type": "notify", "message": "c"},
            {"type": "notify", "message": "d"}
        ]));
        let g = build(&s);
        let l = layout(&g);
        let k = g.edges.iter().position(|e| e.kind == EdgeKind::False).unwrap();
        assert_eq!(g.edges[k].to, 4);
        let r = &l.routes[k];
        assert_eq!(r.len(), 4);
        assert!(r[1][0] > 0.5 && r[2][0] == r[1][0]);
        assert!(l.width >= r[1][0]);
        // no two nodes share a slot
        let mut slots: Vec<(usize, usize)> = (0..g.nodes.len()).map(|v| (l.layer[v], l.col[v])).collect();
        slots.sort();
        slots.dedup();
        assert_eq!(slots.len(), g.nodes.len());
    }

    #[test]
    fn overlapping_long_edges_get_separate_lanes() {
        let s = spec(json!([
            {"type": "condition", "if": "a", "else": 3},
            {"type": "condition", "if": "b", "else": 4},
            {"type": "notify", "message": "c"},
            {"type": "notify", "message": "d"},
            {"type": "notify", "message": "e"}
        ]));
        let g = build(&s);
        let l = layout(&g);
        let lanes: Vec<f32> = g.edges.iter().zip(&l.routes).filter(|(e, _)| e.kind == EdgeKind::False).map(|(_, r)| r[1][0]).collect();
        assert_eq!(lanes.len(), 2);
        assert!((lanes[0] - lanes[1]).abs() >= 0.2);
    }

    #[test]
    fn backward_else_is_not_drawn() {
        let s = spec(json!([{"type": "notify", "message": "a"}, {"type": "condition", "if": "x", "else": 0}]));
        let g = build(&s);
        assert!(!g.edges.iter().any(|e| e.kind == EdgeKind::False));
        let l = layout(&g);
        assert_eq!(l.layer.iter().max(), Some(&3));
    }

    #[test]
    fn continue_else_is_one_edge() {
        let s = spec(json!([{"type": "condition", "if": "x", "else": "continue"}, {"type": "notify", "message": "a"}]));
        let g = build(&s);
        assert_eq!(g.edges.iter().filter(|e| e.from == 1).count(), 1);
    }
}
