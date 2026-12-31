use std::collections::{HashMap, VecDeque};

use super::model::{AreaKind, ExpeditionSnapshot, HungerRiskStatus, TileContent, TileHungerRisk};

fn initial_room(snap: &ExpeditionSnapshot) -> Option<&str> {
    let origin = snap.map.area(&snap.in_area).and_then(|area| {
        let (a, b) = area.endpoints.as_ref()?;
        Some(if area.reversed { b } else { a })
    });
    [
        Some(&snap.in_area),
        snap.retreat_room.as_ref(),
        snap.last_room_id.as_ref(),
        origin,
    ]
    .into_iter()
    .flatten()
    .find(|id| snap.map.area(id).is_some_and(|a| a.kind == AreaKind::Room))
    .map(String::as_str)
}

/// Minimum room entries in map area and tile order.
fn room_distances(snap: &ExpeditionSnapshot) -> Vec<usize> {
    let mut offsets = HashMap::new();
    let mut rooms = Vec::new();
    for area in snap.map.areas.values().filter(|a| !a.tiles.is_empty()) {
        offsets.insert(area.id.as_str(), rooms.len());
        let room = (area.kind == AreaKind::Room).then_some(area.id.as_str());
        rooms.extend(std::iter::repeat_n(room, area.tiles.len()));
    }
    if rooms.is_empty() {
        return Vec::new();
    }
    let start = snap
        .map
        .area(&snap.in_area)
        .and_then(|area| {
            let first = offsets.get(snap.in_area.as_str())?;
            Some(first + area.resolve_tile_pos(snap.in_tile_index))
        })
        .or_else(|| offsets.get(snap.entrance_id.as_str()).copied())
        .unwrap_or(0);

    let mut neighbors = vec![Vec::new(); rooms.len()];
    let mut connect = |a: usize, b: usize| {
        neighbors[a].push(b);
        neighbors[b].push(a);
    };
    for area in snap.map.areas.values() {
        let Some(&first) = offsets.get(area.id.as_str()) else {
            continue;
        };
        if area.kind == AreaKind::Corridor {
            let last = first + area.tiles.len() - 1;
            for tile in first..last {
                connect(tile, tile + 1);
            }
            if let Some((a, b)) = &area.endpoints {
                for (tile, id) in [(first, a), (last, b)] {
                    if let Some(&room) = offsets.get(id.as_str()) {
                        connect(tile, room);
                    }
                }
            }
        }
        for (pos, tile) in area.tiles.iter().enumerate() {
            if let Some(&other) = tile.door_to.as_deref().and_then(|id| offsets.get(id)) {
                connect(first + pos, other);
            }
        }
    }

    let origin = initial_room(snap);
    let mut distances = vec![usize::MAX; rooms.len()];
    distances[start] = 0;
    let mut queue = VecDeque::from([start]);
    while let Some(tile) = queue.pop_front() {
        let count = distances[tile];
        for &next in &neighbors[tile] {
            // Returning to the origin is free until another room has been entered.
            let charge = rooms[next].is_some()
                && rooms[next] != rooms[tile]
                && (count > 0 || rooms[next] != origin);
            let candidate = count + usize::from(charge);
            if candidate < distances[next] {
                distances[next] = candidate;
                if charge {
                    queue.push_back(next);
                } else {
                    queue.push_front(next);
                }
            }
        }
    }
    distances
}

/// Estimate each check independently, ignoring any earlier checks along the way.
pub fn annotate_map_hunger_risk(snap: &mut ExpeditionSnapshot) {
    let distances = room_distances(snap);
    let tiles = snap.map.areas.values_mut().flat_map(|area| &mut area.tiles);
    for (tile, distance) in tiles.zip(distances) {
        tile.hunger_risk = (tile.content == TileContent::HungerCheck).then(|| {
            let min_rooms_to_reach = match distance {
                usize::MAX => 0,
                rooms => rooms,
            };
            let buffer_on_arrival = snap
                .hunger_room_buffer
                .saturating_sub(min_rooms_to_reach as i32);
            let status = if buffer_on_arrival <= 0 {
                HungerRiskStatus::Active
            } else {
                HungerRiskStatus::Buffered
            };
            TileHungerRisk {
                status,
                min_rooms_to_reach,
                buffer_on_arrival,
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::demo::build_demo_expedition;

    #[test]
    fn last_room_prefers_current_room_then_valid_save_fields_then_origin() {
        let mut snap = build_demo_expedition();
        snap.retreat_room = Some("rm_c".into());
        snap.last_room_id = Some("rm_b".into());
        assert_eq!(initial_room(&snap), Some("rm_b"));

        snap.in_area = "cr_b".into();
        assert_eq!(initial_room(&snap), Some("rm_c"));
        snap.retreat_room = Some("cr_b".into());
        assert_eq!(initial_room(&snap), Some("rm_b"));
        snap.last_room_id = Some("missing".into());
        snap.map.areas.get_mut("cr_b").unwrap().reversed = true;
        assert_eq!(initial_room(&snap), Some("rm_c"));
        snap.map.areas.get_mut("cr_b").unwrap().reversed = false;
        assert_eq!(initial_room(&snap), Some("rm_b"));
    }

    #[test]
    fn corridor_start_can_return_to_origin_for_free_and_use_secret_doors() {
        let mut snap = build_demo_expedition();
        snap.in_area = "cr_b".into();
        snap.in_tile_index = Some(3);
        snap.hunger_room_buffer = 1;
        annotate_map_hunger_risk(&mut snap);
        let near = snap.map.areas["cr_d"].tiles[2].hunger_risk;
        let far = &snap.map.areas["cr_i"].tiles[1];
        assert_eq!(
            near,
            Some(TileHungerRisk {
                status: HungerRiskStatus::Buffered,
                min_rooms_to_reach: 0,
                buffer_on_arrival: 1,
            })
        );
        assert!(far.is_active_hunger());
        assert_eq!(far.hunger_risk.unwrap().min_rooms_to_reach, 1);

        snap.in_area = "sec0".into();
        annotate_map_hunger_risk(&mut snap);
        assert_eq!(snap.map.areas["cr_i"].tiles[1].hunger_risk, near);
    }

    #[test]
    fn reversed_corridor_uses_endpoints_without_door_links() {
        let mut snap = build_demo_expedition();
        snap.in_area = "cr_b".into();
        snap.in_tile_index = None;
        snap.retreat_room = None;
        let corridor = snap.map.areas.get_mut("cr_b").unwrap();
        corridor.reversed = true;
        for tile in &mut corridor.tiles {
            tile.door_to = None;
        }
        annotate_map_hunger_risk(&mut snap);
        let via_b = snap.map.areas["cr_d"].tiles[2].hunger_risk.unwrap();
        let via_c = snap.map.areas["cr_i"].tiles[1].hunger_risk.unwrap();
        assert_eq!(via_b.min_rooms_to_reach, 1);
        assert_eq!(via_c.min_rooms_to_reach, 0);
    }

    #[test]
    fn returning_to_the_initial_room_counts_after_entering_another_room() {
        let mut snap = build_demo_expedition();
        snap.in_area = "cr_a".into();
        snap.retreat_room = Some("rm_c".into());
        annotate_map_hunger_risk(&mut snap);
        let via_c = snap.map.areas["cr_i"].tiles[1].hunger_risk.unwrap();
        assert_eq!(via_c.min_rooms_to_reach, 2);
    }

    #[test]
    fn unreachable_checks_keep_current_buffer_and_other_tiles_lose_stale_risk() {
        let mut snap = build_demo_expedition();
        snap.hunger_room_buffer = 2;
        snap.map.areas.get_mut("cr_d").unwrap().tiles[2].content = TileContent::Empty;
        let corridor = snap.map.areas.get_mut("cr_i").unwrap();
        corridor.endpoints = None;
        for tile in &mut corridor.tiles {
            tile.door_to = None;
        }
        annotate_map_hunger_risk(&mut snap);
        assert!(snap.map.areas["cr_d"].tiles[2].hunger_risk.is_none());
        let risk = snap.map.areas["cr_i"].tiles[1].hunger_risk.unwrap();
        assert_eq!(risk.min_rooms_to_reach, 0);
        assert_eq!(risk.buffer_on_arrival, 2);
    }
}
