use std::collections::BTreeSet;

use serde::Serialize;

use super::graph::DungeonGraph;
use super::hunger::{HungerSimState, simulate_path_hunger};
use super::model::{AreaKind, DungeonMap, ExpeditionSnapshot, TileContent};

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

/// Compute the shortest route from `from_area` to `to_area`.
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
    let graph = DungeonGraph::from_map(map);
    let start = graph.resolve_tile_node(map, from_area, from_tile_index)?;
    let dest = map.area(to_area)?;
    let target = if dest.kind == AreaKind::Room || to_tile_index.is_some() {
        Some(graph.resolve_tile_node(map, to_area, to_tile_index)?)
    } else {
        None
    };
    let path = graph.bfs_path_to(start, |node| match target {
        Some(goal) => node == goal,
        None => graph.nodes[node].area_id == to_area,
    })?;

    let steps = path.iter().map(|&node| {
        let id = graph.nodes[node];
        let tile = &map.areas[id.area_id].tiles[id.vec_pos];
        (id, tile)
    });
    let hunger = simulate_path_hunger(
        initial_hunger,
        steps
            .clone()
            .map(|(id, tile)| (id.area_id, id.is_room, tile.content)),
    );
    let mut areas: Vec<String> = Vec::new();
    let mut tiles = Vec::with_capacity(path.len());
    let mut highlighted_coords = BTreeSet::new();
    let mut rooms_crossed = 0;
    let mut corridor_tiles = 0;
    let mut battles = 0;
    let mut obstacles = 0;
    let mut traps = 0;
    let mut curios = 0;
    for (i, (id, tile)) in steps.enumerate() {
        if areas.last().is_none_or(|last| last != id.area_id) {
            areas.push(id.area_id.to_owned());
        }
        tiles.push(RouteTileStep {
            area_id: id.area_id.to_owned(),
            tile_index: id.tile_index,
            mx: tile.mx,
            my: tile.my,
            gx: tile.gx,
            gy: tile.gy,
        });
        highlighted_coords.insert((tile.gx, tile.gy));
        if i > 0 {
            if id.is_room {
                rooms_crossed += 1;
            } else {
                corridor_tiles += 1;
            }
        }
        // A BFS predecessor path never repeats a node. Count each tile once,
        // excluding the standing tile unless it is itself the destination.
        if i > 0 || path.len() == 1 {
            battles += usize::from(tile.content.has_battle());
            obstacles += usize::from(tile.content == TileContent::Obstacle);
            traps += usize::from(tile.content == TileContent::Trap);
            curios += usize::from(tile.curio.is_some());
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::demo::build_demo_expedition;
    use crate::game::loader::recompute_stats_and_alerts;

    #[test]
    fn reversed_sparse_corridor_distinguishes_nearest_and_exact_targets() {
        let mut snap = build_demo_expedition();
        let corridor = snap.map.areas.get_mut("cr_b").unwrap();
        corridor.reversed = true;
        for (pos, tile) in corridor.tiles.iter_mut().enumerate() {
            tile.index = pos * 10;
        }
        let map = &snap.map;
        let nearest = compute_route(map, "rm_c", "cr_b").unwrap();
        assert_eq!(nearest.tiles.last().unwrap().tile_index, 50);
        assert_eq!(nearest.corridor_tiles, 1);
        let exact = compute_route_from_tile(map, "cr_b", None, "cr_b", Some(30)).unwrap();
        assert!(exact.tiles.iter().map(|t| t.tile_index).eq([50, 40, 30]));
        assert_eq!((exact.battles, exact.curios), (1, 1));
        let from_battle = compute_route_from_tile(map, "cr_b", Some(30), "rm_b", None).unwrap();
        assert_eq!((from_battle.battles, from_battle.traps), (0, 1));
        let same = compute_route_from_tile(map, "cr_b", Some(30), "cr_b", Some(30)).unwrap();
        assert_eq!((same.battles, same.corridor_tiles), (1, 0));
    }

    fn hunger_chain() -> ExpeditionSnapshot {
        let mut snap = build_demo_expedition();
        snap.map
            .areas
            .retain(|id, _| matches!(id.as_str(), "rm_a" | "cr_a" | "rm_b" | "cr_b" | "rm_c"));
        snap.in_area = "rm_a".into();
        snap.retreat_room = Some("rm_a".into());
        snap.map.areas.get_mut("cr_a").unwrap().tiles[1].content = TileContent::HungerCheck;
        snap
    }

    #[test]
    fn hunger_retreat_room_controls_both_risk_and_route_buffer() {
        let mut snap = hunger_chain();
        snap.in_area = "cr_a".into();
        snap.in_tile_index = Some(3);
        snap.hunger_room_buffer = 1;
        snap.map.areas.get_mut("cr_b").unwrap().tiles[2].content = TileContent::HungerCheck;
        for (origin, rooms, buffer, counts) in [("rm_a", 1, 0, (1, 0)), ("rm_b", 0, 1, (0, 1))] {
            snap.retreat_room = Some(origin.into());
            recompute_stats_and_alerts(&mut snap);
            let risk = snap.map.areas["cr_b"].tiles[2].hunger_risk.unwrap();
            assert_eq!(
                (risk.min_rooms_to_reach, risk.buffer_on_arrival),
                (rooms, buffer)
            );
            let route = compute_route_for_snapshot(&snap, "rm_c", None).unwrap();
            assert_eq!((route.hunger_checks, route.buffered_hunger_passes), counts);
        }
    }

    #[test]
    fn hunger_adjacent_checks_serialize_independent_risks_and_sequential_passes() {
        let mut snap = hunger_chain();
        snap.map.areas.get_mut("cr_a").unwrap().tiles[2].content = TileContent::HungerCheck;
        let route = compute_route_from_tile(&snap.map, "cr_a", Some(0), "cr_a", Some(2)).unwrap();
        let json = serde_json::to_value(route).unwrap();
        assert_eq!(json["hunger_checks"], 1);
        assert_eq!(json["buffered_hunger_passes"], 1);

        snap.hunger_room_buffer = 2;
        recompute_stats_and_alerts(&mut snap);
        assert_eq!(snap.stats.buffered_hunger_checks, 2);
        let tile = &snap.map.areas["cr_a"].tiles[2];
        assert_eq!(
            serde_json::to_value(tile).unwrap()["hunger_risk"],
            serde_json::json!({
                "status": "buffered", "min_rooms_to_reach": 0, "buffer_on_arrival": 2
            })
        );
    }

    #[test]
    fn hunger_one_meal_covers_two_checks_one_room_apart() {
        let mut snap = hunger_chain();
        snap.map.areas.get_mut("cr_b").unwrap().tiles[2].content = TileContent::HungerCheck;
        recompute_stats_and_alerts(&mut snap);
        assert_eq!(snap.stats.hunger_checks, 2);
        for route in [
            compute_route_for_snapshot(&snap, "rm_c", None).unwrap(),
            compute_route(&snap.map, "rm_a", "rm_c").unwrap(),
        ] {
            assert_eq!((route.hunger_checks, route.buffered_hunger_passes), (1, 1));
        }
    }
}
