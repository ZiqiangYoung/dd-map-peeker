use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet, BinaryHeap, HashMap};

use serde::Serialize;

use crate::game::model::{AreaKind, DungeonMap, TileContent};

/// Computed tactical shortest path from the party's current position to a target area.
#[derive(Debug, Clone, Serialize)]
pub struct RoutePlan {
    pub from_area: String,
    pub to_area: String,
    /// Ordered list of area IDs traversed (inclusive of start and end).
    pub areas: Vec<String>,
    /// Set of grid coordinates `(gx, gy)` highlighted on the map canvas.
    pub highlighted_coords: BTreeSet<(i32, i32)>,
    pub rooms_crossed: usize,
    pub corridor_tiles: usize,
    pub battles: usize,
    pub obstacles: usize,
    pub traps: usize,
    pub hunger_checks: usize,
    pub curios: usize,
}

#[derive(Debug, Clone, Eq, PartialEq)]
struct State {
    cost: usize,
    area: String,
}

impl Ord for State {
    fn cmp(&self, other: &Self) -> Ordering {
        other
            .cost
            .cmp(&self.cost)
            .then_with(|| self.area.cmp(&other.area))
    }
}

impl PartialOrd for State {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// Build an undirected adjacency graph over all areas (rooms + corridors + secret doors).
fn build_adjacency(map: &DungeonMap) -> BTreeMap<String, Vec<(String, usize)>> {
    let mut adj: BTreeMap<String, Vec<(String, usize)>> = BTreeMap::new();

    for area in map.areas.values() {
        adj.entry(area.id.clone()).or_default();

        if area.kind == AreaKind::Corridor {
            let weight = area.tiles.len().max(1);
            if let Some((a, b)) = &area.endpoints {
                if map.areas.contains_key(a) {
                    adj.entry(area.id.clone())
                        .or_default()
                        .push((a.clone(), 1));
                    adj.entry(a.clone())
                        .or_default()
                        .push((area.id.clone(), weight));
                }
                if map.areas.contains_key(b) {
                    adj.entry(area.id.clone())
                        .or_default()
                        .push((b.clone(), 1));
                    adj.entry(b.clone())
                        .or_default()
                        .push((area.id.clone(), weight));
                }
            }

            // Secret door connections inside corridors
            for tile in &area.tiles {
                if tile.content == TileContent::SecretEntrance
                    && let Some(target) = &tile.door_to
                    && map.areas.contains_key(target)
                {
                    adj.entry(area.id.clone())
                        .or_default()
                        .push((target.clone(), 1));
                    adj.entry(target.clone())
                        .or_default()
                        .push((area.id.clone(), 1));
                }
            }
        }
    }

    adj
}

/// Compute the shortest route from `from_area` to `to_area` using Dijkstra over tile distance.
pub fn compute_route(map: &DungeonMap, from_area: &str, to_area: &str) -> Option<RoutePlan> {
    if !map.areas.contains_key(from_area) || !map.areas.contains_key(to_area) {
        return None;
    }

    let adj = build_adjacency(map);
    let mut dist: HashMap<String, usize> = HashMap::new();
    let mut prev: HashMap<String, String> = HashMap::new();
    let mut heap = BinaryHeap::new();

    dist.insert(from_area.to_string(), 0);
    heap.push(State {
        cost: 0,
        area: from_area.to_string(),
    });

    while let Some(State { cost, area }) = heap.pop() {
        if area == to_area {
            break;
        }
        if dist.get(&area).is_some_and(|&best| cost > best) {
            continue;
        }
        if let Some(neighbors) = adj.get(&area) {
            for (next, step_cost) in neighbors {
                let next_cost = cost + step_cost;
                if dist.get(next).is_none_or(|&best| next_cost < best) {
                    dist.insert(next.clone(), next_cost);
                    prev.insert(next.clone(), area.clone());
                    heap.push(State {
                        cost: next_cost,
                        area: next.clone(),
                    });
                }
            }
        }
    }

    if from_area != to_area && !prev.contains_key(to_area) {
        return None;
    }

    let mut areas = vec![to_area.to_string()];
    let mut cur = to_area.to_string();
    while cur != from_area {
        let p = prev.get(&cur)?.clone();
        areas.push(p.clone());
        cur = p;
    }
    areas.reverse();

    let mut highlighted_coords = BTreeSet::new();
    let mut rooms_crossed = 0usize;
    let mut corridor_tiles = 0usize;
    let mut battles = 0usize;
    let mut obstacles = 0usize;
    let mut traps = 0usize;
    let mut hunger_checks = 0usize;
    let mut curios = 0usize;

    for (idx, aid) in areas.iter().enumerate() {
        let Some(area) = map.areas.get(aid) else {
            continue;
        };
        for tile in &area.tiles {
            highlighted_coords.insert((tile.gx, tile.gy));
        }

        // Skip counting hazards already standing inside the starting room (idx == 0)
        // unless the user selected the starting area itself.
        let count_hazards = idx > 0 || areas.len() == 1;
        if area.kind == AreaKind::Room {
            if idx > 0 {
                rooms_crossed += 1;
            }
        } else {
            corridor_tiles += area.tiles.len();
        }

        if count_hazards {
            for tile in &area.tiles {
                if tile.content.has_battle() {
                    battles += 1;
                }
                match tile.content {
                    TileContent::Obstacle => obstacles += 1,
                    TileContent::Trap => traps += 1,
                    TileContent::HungerCheck => hunger_checks += 1,
                    _ => {}
                }
                if tile.curio.is_some() {
                    curios += 1;
                }
            }
        }
    }

    Some(RoutePlan {
        from_area: from_area.to_string(),
        to_area: to_area.to_string(),
        areas,
        highlighted_coords,
        rooms_crossed,
        corridor_tiles,
        battles,
        obstacles,
        traps,
        hunger_checks,
        curios,
    })
}
