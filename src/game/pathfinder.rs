use std::cmp::Ordering;
use std::collections::{BTreeSet, BinaryHeap, HashMap, HashSet};

use serde::Serialize;

use crate::game::hunger::{HungerSimState, simulate_path_hunger};
use crate::game::model::{AreaKind, DungeonMap, ExpeditionSnapshot, TileContent};

/// A single tile coordinate along a computed point-to-point shortest route.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct RouteTileStep {
    pub area_id: String,
    pub tile_index: usize,
    pub mx: f32,
    pub my: f32,
    pub gx: i32,
    pub gy: i32,
}

/// Computed tactical shortest path from the party's current position to a target area/tile.
#[derive(Debug, Clone, Serialize)]
pub struct RoutePlan {
    pub from_area: String,
    pub to_area: String,
    /// Ordered list of area IDs traversed (inclusive of start and end).
    pub areas: Vec<String>,
    /// Ordered tile-by-tile path from start tile to destination tile.
    pub tiles: Vec<RouteTileStep>,
    /// Set of grid coordinates `(gx, gy)` highlighted on the map canvas.
    pub highlighted_coords: BTreeSet<(i32, i32)>,
    pub rooms_crossed: usize,
    pub corridor_tiles: usize,
    pub battles: usize,
    pub obstacles: usize,
    pub traps: usize,
    pub hunger_checks: usize,
    #[serde(default)]
    pub buffered_hunger_passes: usize,
    pub curios: usize,
}

#[derive(Debug, Clone)]
struct PathNode {
    area_id: String,
    tile_index: usize,
    mx: f32,
    my: f32,
    gx: i32,
    gy: i32,
    is_room: bool,
    content: TileContent,
    has_curio: bool,
}

#[derive(Debug, Clone, Eq, PartialEq)]
struct State {
    cost: usize,
    node: usize,
}

impl Ord for State {
    fn cmp(&self, other: &Self) -> Ordering {
        other
            .cost
            .cmp(&self.cost)
            .then_with(|| self.node.cmp(&other.node))
    }
}

impl PartialOrd for State {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// Compute the shortest route from `from_area` to `to_area` using tile-level Dijkstra.
pub fn compute_route(map: &DungeonMap, from_area: &str, to_area: &str) -> Option<RoutePlan> {
    compute_route_from_tile(map, from_area, None, to_area, None)
}

/// Compute a shortest route with the party's saved hunger buffer and last room.
pub fn compute_route_for_snapshot(
    snap: &ExpeditionSnapshot,
    to_area: &str,
    to_tile_index: Option<usize>,
) -> Option<RoutePlan> {
    compute_route_with_hunger(
        &snap.map,
        &snap.in_area,
        snap.in_tile_index,
        to_area,
        to_tile_index,
        HungerSimState::from_snapshot(snap),
    )
}

/// Compute the shortest route from `(from_area, from_tile_index)` to `(to_area, to_tile_index)`
/// at exact tile granularity so mid-corridor starts, reversed corridors, and secret doors
/// report accurate distances, hazards, and polylines.
pub fn compute_route_from_tile(
    map: &DungeonMap,
    from_area: &str,
    from_tile_index: Option<usize>,
    to_area: &str,
    to_tile_index: Option<usize>,
) -> Option<RoutePlan> {
    let area = map.area(from_area)?;
    let last_room = match area.kind {
        AreaKind::Room => Some(area.id.clone()),
        AreaKind::Corridor => area
            .endpoints
            .as_ref()
            .map(|(a, b)| if area.reversed { b.clone() } else { a.clone() }),
    };
    compute_route_with_hunger(
        map,
        from_area,
        from_tile_index,
        to_area,
        to_tile_index,
        HungerSimState {
            buffer: 0,
            last_room,
        },
    )
}

fn compute_route_with_hunger(
    map: &DungeonMap,
    from_area: &str,
    from_tile_index: Option<usize>,
    to_area: &str,
    to_tile_index: Option<usize>,
    initial_hunger: HungerSimState,
) -> Option<RoutePlan> {
    let start_area = map.areas.get(from_area)?;
    let dest_area = map.areas.get(to_area)?;
    if start_area.tiles.is_empty() || dest_area.tiles.is_empty() {
        return None;
    }

    let mut nodes = Vec::new();
    let mut index_of: HashMap<(String, usize), usize> = HashMap::new();

    for area in map.areas.values() {
        let is_room = area.kind == AreaKind::Room;
        for (vec_pos, tile) in area.tiles.iter().enumerate() {
            let id = nodes.len();
            index_of.insert((area.id.clone(), vec_pos), id);
            nodes.push(PathNode {
                area_id: area.id.clone(),
                tile_index: tile.index,
                mx: tile.mx,
                my: tile.my,
                gx: tile.gx,
                gy: tile.gy,
                is_room,
                content: tile.content,
                has_curio: tile.curio.is_some(),
            });
        }
    }

    let mut adj = vec![Vec::new(); nodes.len()];
    let mut add_edge = |a: usize, b: usize| {
        if a != b {
            if !adj[a].contains(&b) {
                adj[a].push(b);
            }
            if !adj[b].contains(&a) {
                adj[b].push(a);
            }
        }
    };

    for area in map.areas.values() {
        let len = area.tiles.len();
        if len == 0 {
            continue;
        }
        if area.kind == AreaKind::Corridor {
            for i in 0..len.saturating_sub(1) {
                if let (Some(&u), Some(&v)) = (
                    index_of.get(&(area.id.clone(), i)),
                    index_of.get(&(area.id.clone(), i + 1)),
                ) {
                    add_edge(u, v);
                }
            }
            if let Some((end_a, end_b)) = &area.endpoints {
                if let (Some(&u), Some(&v)) = (
                    index_of.get(&(area.id.clone(), 0)),
                    index_of.get(&(end_a.clone(), 0)),
                ) {
                    add_edge(u, v);
                }
                if let (Some(&u), Some(&v)) = (
                    index_of.get(&(area.id.clone(), len - 1)),
                    index_of.get(&(end_b.clone(), 0)),
                ) {
                    add_edge(u, v);
                }
            }
        }

        for (vec_pos, tile) in area.tiles.iter().enumerate() {
            if let Some(target_area) = &tile.door_to
                && let (Some(&u), Some(&v)) = (
                    index_of.get(&(area.id.clone(), vec_pos)),
                    index_of.get(&(target_area.clone(), 0)),
                )
            {
                add_edge(u, v);
            }
        }
    }

    for neighbors in &mut adj {
        neighbors.sort_unstable();
    }

    let start_vec_pos = start_area.resolve_tile_pos(from_tile_index);
    let start_node = *index_of.get(&(from_area.to_string(), start_vec_pos))?;

    let exact_target_node = if dest_area.kind == AreaKind::Room || to_tile_index.is_some() {
        let dest_vec_pos = dest_area.resolve_tile_pos(to_tile_index);
        Some(*index_of.get(&(to_area.to_string(), dest_vec_pos))?)
    } else {
        None
    };

    let mut dist = vec![usize::MAX; nodes.len()];
    let mut prev = vec![None; nodes.len()];
    let mut heap = BinaryHeap::new();

    dist[start_node] = 0;
    heap.push(State {
        cost: 0,
        node: start_node,
    });

    let mut reached_target = None;
    while let Some(State { cost, node }) = heap.pop() {
        if cost > dist[node] {
            continue;
        }
        let is_goal = match exact_target_node {
            Some(goal) => node == goal,
            None => nodes[node].area_id == to_area,
        };
        if is_goal {
            reached_target = Some(node);
            break;
        }
        for &next in &adj[node] {
            let next_cost = cost + 1;
            if next_cost < dist[next] {
                dist[next] = next_cost;
                prev[next] = Some(node);
                heap.push(State {
                    cost: next_cost,
                    node: next,
                });
            }
        }
    }

    let end_node = reached_target?;
    let mut node_path = vec![end_node];
    let mut cur = end_node;
    while cur != start_node {
        cur = prev[cur]?;
        node_path.push(cur);
    }
    node_path.reverse();

    let mut areas: Vec<String> = Vec::new();
    let mut tiles = Vec::with_capacity(node_path.len());
    let mut highlighted_coords = BTreeSet::new();
    let mut rooms_crossed = 0usize;
    let mut corridor_tiles = 0usize;
    let mut battles = 0usize;
    let mut obstacles = 0usize;
    let mut traps = 0usize;
    let hunger = simulate_path_hunger(
        initial_hunger,
        node_path.iter().map(|&id| {
            let n = &nodes[id];
            (n.area_id.as_str(), n.is_room, n.content)
        }),
    );
    let mut curios = 0usize;
    let mut seen_nodes = HashSet::new();

    for (step_idx, &nid) in node_path.iter().enumerate() {
        let n = &nodes[nid];
        if areas.last().is_none_or(|last| last != &n.area_id) {
            areas.push(n.area_id.clone());
        }
        tiles.push(RouteTileStep {
            area_id: n.area_id.clone(),
            tile_index: n.tile_index,
            mx: n.mx,
            my: n.my,
            gx: n.gx,
            gy: n.gy,
        });
        highlighted_coords.insert((n.gx, n.gy));

        // Skip counting the tile the party is already standing on (unless start == end)
        let count_step = step_idx > 0 || node_path.len() == 1;
        if step_idx > 0 {
            if n.is_room {
                rooms_crossed += 1;
            } else {
                corridor_tiles += 1;
            }
        }

        if count_step && seen_nodes.insert(nid) {
            if n.content.has_battle() {
                battles += 1;
            }
            match n.content {
                TileContent::Obstacle => obstacles += 1,
                TileContent::Trap => traps += 1,
                _ => {}
            }
            if n.has_curio {
                curios += 1;
            }
        }
    }

    Some(RoutePlan {
        from_area: from_area.to_string(),
        to_area: to_area.to_string(),
        areas,
        tiles,
        highlighted_coords,
        rooms_crossed,
        corridor_tiles,
        battles,
        obstacles,
        traps,
        hunger_checks: hunger.triggered_checks,
        buffered_hunger_passes: hunger.suppressed_passes,
        curios,
    })
}
