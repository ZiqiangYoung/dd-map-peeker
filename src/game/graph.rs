//! Tile topology and searches shared by routing, hunger and planning.
use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap, VecDeque};
use std::ops::Range;

use super::model::{AreaKind, DungeonMap, ExpeditionSnapshot};

/// The index into `DungeonGraph::nodes` is the node ID. Neither tile number
/// below is a node ID, and only the vector position may index `Area::tiles`.
#[derive(Debug, Clone, Copy)]
pub(crate) struct TileId<'a> {
    pub area_id: &'a str,
    pub vec_pos: usize,
    pub tile_index: usize,
    pub is_room: bool,
}

pub(crate) struct DungeonGraph<'a> {
    pub nodes: Vec<TileId<'a>>,
    pub adj: Vec<Vec<usize>>,
    ranges: HashMap<&'a str, Range<usize>>,
}

pub(crate) struct ShortestPathTree {
    /// Unreachable nodes have distance `i64::MAX`.
    pub dist: Vec<i64>,
    pub prev: Vec<Option<usize>>,
}

impl ShortestPathTree {
    fn new(len: usize, start: usize) -> Self {
        let mut dist = vec![i64::MAX; len];
        dist[start] = 0;
        Self {
            dist,
            prev: vec![None; len],
        }
    }

    /// Includes both the start and the destination.
    pub fn reconstruct_path(&self, end: usize) -> Option<Vec<usize>> {
        if *self.dist.get(end)? == i64::MAX {
            return None;
        }
        let mut path = vec![end];
        let mut node = end;
        while let Some(parent) = self.prev[node] {
            path.push(parent);
            node = parent;
        }
        path.reverse();
        Some(path)
    }
}

impl<'a> DungeonGraph<'a> {
    pub fn from_map(map: &'a DungeonMap) -> Self {
        let mut nodes = Vec::new();
        let mut ranges = HashMap::new();
        for area in map.areas.values() {
            let first = nodes.len();
            for (vec_pos, tile) in area.tiles.iter().enumerate() {
                nodes.push(TileId {
                    area_id: &area.id,
                    vec_pos,
                    tile_index: tile.index,
                    is_room: area.kind == AreaKind::Room,
                });
            }
            ranges.insert(area.id.as_str(), first..nodes.len());
        }

        let mut adj = vec![Vec::new(); nodes.len()];
        let mut connect = |u: usize, v: usize| {
            if u != v {
                adj[u].push(v);
                adj[v].push(u);
            }
        };
        let first_node = |id: &str| ranges.get(id)?.clone().next();
        for area in map.areas.values() {
            let Some(first) = first_node(&area.id) else {
                continue;
            };
            if area.kind == AreaKind::Corridor {
                let last = first + area.tiles.len() - 1;
                for node in first..last {
                    connect(node, node + 1);
                }
                if let Some((a, b)) = &area.endpoints {
                    for (node, room) in [(first, a), (last, b)] {
                        if let Some(other) = first_node(room) {
                            connect(node, other);
                        }
                    }
                }
            }
            for (pos, tile) in area.tiles.iter().enumerate() {
                if let Some(other) = tile.door_to.as_deref().and_then(first_node) {
                    connect(first + pos, other);
                }
            }
        }
        for neighbors in &mut adj {
            neighbors.sort_unstable();
            neighbors.dedup();
        }
        Self { nodes, adj, ranges }
    }

    pub fn node_at(&self, area_id: &str, vec_pos: usize) -> Option<usize> {
        self.ranges.get(area_id)?.clone().nth(vec_pos)
    }

    pub fn resolve_tile_node(
        &self,
        map: &DungeonMap,
        area_id: &str,
        tile_index: Option<usize>,
    ) -> Option<usize> {
        self.node_at(area_id, map.area(area_id)?.resolve_tile_pos(tile_index))
    }

    pub fn resolve_snapshot_start(&self, snap: &ExpeditionSnapshot) -> Option<usize> {
        self.resolve_tile_node(&snap.map, &snap.in_area, snap.in_tile_index)
            .or_else(|| self.node_at(&snap.entrance_id, 0))
            .or_else(|| (!self.nodes.is_empty()).then_some(0))
    }

    pub fn bfs(&self, start: usize) -> ShortestPathTree {
        self.bfs_until(start, |_| false, |_| true).0
    }

    pub fn bfs_allowed(&self, start: usize, blocked: &[bool]) -> ShortestPathTree {
        self.bfs_until(start, |_| false, |v| !blocked[v]).0
    }

    pub fn bfs_path_to(&self, start: usize, goal: impl Fn(usize) -> bool) -> Option<Vec<usize>> {
        let (tree, end) = self.bfs_until(start, goal, |_| true);
        tree.reconstruct_path(end?)
    }

    fn bfs_until(
        &self,
        start: usize,
        goal: impl Fn(usize) -> bool,
        allowed: impl Fn(usize) -> bool,
    ) -> (ShortestPathTree, Option<usize>) {
        let mut tree = ShortestPathTree::new(self.nodes.len(), start);
        let mut queue = VecDeque::from([start]);
        while let Some(u) = queue.pop_front() {
            if goal(u) {
                return (tree, Some(u));
            }
            for &v in &self.adj[u] {
                if tree.dist[v] == i64::MAX && allowed(v) {
                    tree.dist[v] = tree.dist[u] + 1;
                    tree.prev[v] = Some(u);
                    queue.push_back(v);
                }
            }
        }
        (tree, None)
    }

    /// A blocked tile cannot be entered. The standing tile is always reachable.
    pub fn bfs_reachable(&self, start: usize, blocked: &[bool]) -> Vec<bool> {
        let mut reached = vec![false; self.nodes.len()];
        let mut queue = VecDeque::from([start]);
        reached[start] = true;
        while let Some(u) = queue.pop_front() {
            for &v in &self.adj[u] {
                if !blocked[v] && !reached[v] {
                    reached[v] = true;
                    queue.push_back(v);
                }
            }
        }
        reached
    }

    /// For each edge, `transition((node, layer), neighbor)` returns the next
    /// layer and whether the edge costs one, or None to skip it.
    /// Distances are indexed by `[node][layer]`, with `usize::MAX` for unreachable states.
    pub fn zero_one_bfs<const L: usize>(
        &self,
        start: (usize, usize),
        transition: impl Fn((usize, usize), usize) -> Option<(usize, bool)>,
    ) -> Vec<[usize; L]> {
        let mut dist = vec![[usize::MAX; L]; self.nodes.len()];
        dist[start.0][start.1] = 0;
        let mut queue = VecDeque::from([(start, 0)]);
        while let Some(((u, layer), cost)) = queue.pop_front() {
            if cost != dist[u][layer] {
                continue;
            }
            for &v in &self.adj[u] {
                let Some((next, charge)) = transition((u, layer), v) else {
                    continue;
                };
                let candidate = cost + usize::from(charge);
                if candidate < dist[v][next] {
                    dist[v][next] = candidate;
                    let entry = ((v, next), candidate);
                    if charge {
                        queue.push_back(entry);
                    } else {
                        queue.push_front(entry);
                    }
                }
            }
        }
        dist
    }

    /// The start is free. Entry costs must be nonnegative, or None for blocked nodes.
    pub fn dijkstra(
        &self,
        start: usize,
        enter_cost: impl Fn(usize) -> Option<i64>,
    ) -> ShortestPathTree {
        let mut tree = ShortestPathTree::new(self.nodes.len(), start);
        let mut heap = BinaryHeap::from([Reverse((0_i64, start))]);
        while let Some(Reverse((cost, u))) = heap.pop() {
            if cost != tree.dist[u] {
                continue;
            }
            for &v in &self.adj[u] {
                let Some(weight) = enter_cost(v) else {
                    continue;
                };
                assert!(weight >= 0, "Dijkstra requires nonnegative costs");
                let candidate = cost.saturating_add(weight);
                if candidate < tree.dist[v] {
                    tree.dist[v] = candidate;
                    tree.prev[v] = Some(u);
                    heap.push(Reverse((candidate, v)));
                }
            }
        }
        tree
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::demo::build_demo_expedition;

    #[test]
    fn sparse_indices_resolve_to_vector_positions_and_distinct_node_ids() {
        let mut snap = build_demo_expedition();
        let corridor = snap.map.areas.get_mut("cr_b").unwrap();
        corridor.reversed = true;
        for (pos, tile) in corridor.tiles.iter_mut().enumerate() {
            tile.index = 100 + 3 * pos;
        }
        snap.in_area = "cr_b".into();
        snap.in_tile_index = Some(106);
        let graph = DungeonGraph::from_map(&snap.map);
        let node = graph.resolve_snapshot_start(&snap).unwrap();
        assert_eq!(node, snap.map.areas["cr_a"].tiles.len() + 2);
        assert_eq!(graph.node_at("cr_b", 2), Some(node));
        assert_eq!(graph.nodes[node].vec_pos, 2);
        assert_eq!(graph.nodes[node].tile_index, 106);
        assert_eq!(graph.node_at("cr_b", 6), None);
        assert_eq!(
            graph.resolve_tile_node(&snap.map, "cr_b", None),
            graph.node_at("cr_b", 5)
        );
    }

    #[test]
    fn start_falls_back_to_entrance_then_first_node_then_none() {
        let mut snap = build_demo_expedition();
        snap.map.areas.get_mut("rm_b").unwrap().tiles.clear();
        let graph = DungeonGraph::from_map(&snap.map);
        assert_eq!(graph.node_at("rm_b", 0), None);
        assert_eq!(
            graph.resolve_snapshot_start(&snap),
            graph.node_at("rm_a", 0)
        );
        snap.entrance_id = "missing".into();
        assert_eq!(graph.resolve_snapshot_start(&snap), Some(0));
        snap.map.areas.clear();
        assert_eq!(
            DungeonGraph::from_map(&snap.map).resolve_snapshot_start(&snap),
            None
        );
    }

    #[test]
    fn endpoint_fallback_and_secret_doors_are_symmetric_sorted_and_unique() {
        let mut snap = build_demo_expedition();
        snap.map.areas.get_mut("cr_i").unwrap().tiles[0].door_to = None;
        let graph = DungeonGraph::from_map(&snap.map);
        for (u, neighbors) in graph.adj.iter().enumerate() {
            assert!(neighbors.windows(2).all(|pair| pair[0] < pair[1]));
            for &v in neighbors {
                assert_ne!(u, v);
                assert!(graph.adj[v].contains(&u));
            }
        }
        let start = graph.node_at("rm_c", 0).unwrap();
        let end = graph.node_at("sec0", 0).unwrap();
        let door = graph.node_at("cr_i", 3).unwrap();
        let tree = graph.bfs(start);
        assert_eq!(tree.dist[end], 5);
        assert_eq!(tree.prev[end], Some(door));
        assert_eq!(tree.reconstruct_path(start), Some(vec![start]));
        assert_eq!(
            graph.bfs_path_to(start, |n| n == end || n == door),
            tree.reconstruct_path(door)
        );
        let mut blocked = vec![false; graph.nodes.len()];
        blocked[door] = true;
        let reached = graph.bfs_reachable(start, &blocked);
        assert!(reached[start]);
        assert!(!reached[door] && !reached[end]);
    }

    #[test]
    fn weighted_search_takes_a_detour_and_respects_blocked_entries() {
        let snap = build_demo_expedition();
        let graph = DungeonGraph::from_map(&snap.map);
        let start = graph.node_at("rm_b", 0).unwrap();
        let end = graph.node_at("rm_c", 0).unwrap();
        let expensive = graph.node_at("cr_b", 1).unwrap();
        let tree = graph.dijkstra(start, |n| Some(if n == expensive { 100 } else { 1 }));
        let path = tree.reconstruct_path(end).unwrap();
        assert!(!path.contains(&expensive));
        assert_eq!(tree.dist[end], (path.len() - 1) as i64);
        assert!(tree.dist[end] > graph.bfs(start).dist[end]);
        let blocked = graph.dijkstra(start, |n| (n != end).then_some(0));
        assert_eq!(blocked.reconstruct_path(end), None);
        assert_eq!(blocked.dist[expensive], 0);
    }

    #[test]
    fn zero_one_bfs_keeps_independent_layers_and_improves_a_costly_edge() {
        let mut snap = build_demo_expedition();
        // A second door provides a free detour around the charged first edge.
        snap.map.areas.get_mut("cr_a").unwrap().tiles[1].door_to = Some("rm_a".into());
        let graph = DungeonGraph::from_map(&snap.map);
        let start = graph.node_at("rm_a", 0).unwrap();
        let first = graph.node_at("cr_a", 0).unwrap();
        let second = graph.node_at("cr_a", 1).unwrap();
        let dist = graph.zero_one_bfs::<2>((start, 0), |(u, layer), v| {
            if v == start {
                None
            } else if u == first && v == second {
                Some((1, true))
            } else {
                Some((layer, u == start && v == first))
            }
        });
        assert_eq!(dist[start], [0, usize::MAX]);
        assert_eq!(dist[first], [0, 1]);
        assert_eq!(dist[second], [0, 1]);
    }
}
