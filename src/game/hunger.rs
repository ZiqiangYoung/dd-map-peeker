//! Hunger along a specific path and per-tile risk from the current save.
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

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HungerSimState {
    pub buffer: i32,
    pub last_room: Option<String>,
}

impl HungerSimState {
    pub fn from_snapshot(snap: &ExpeditionSnapshot) -> Self {
        Self {
            buffer: snap.hunger_room_buffer,
            last_room: initial_room(snap).map(str::to_owned),
        }
    }

    /// Advance onto one tile. A check stays on its tile even after it fires.
    pub fn step(
        &mut self,
        prev_area: &str,
        area_id: &str,
        is_room: bool,
        content: TileContent,
    ) -> bool {
        if is_room && area_id != prev_area {
            if self.last_room.is_some() && self.last_room.as_deref() != Some(area_id) {
                self.buffer = self.buffer.saturating_sub(1);
            }
            self.last_room = Some(area_id.to_owned());
        }
        if !is_room && content == TileContent::HungerCheck && self.buffer <= 0 {
            self.buffer = self.buffer.max(2);
            return true;
        }
        false
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PathHungerSummary {
    pub triggered_checks: usize,
    pub suppressed_passes: usize,
    pub final_buffer: i32,
}

/// Steps are (area ID, is room, content), including the party's standing tile.
/// Only subsequent visits count, including repeat visits to the same check.
pub fn simulate_path_hunger<'a>(
    mut state: HungerSimState,
    steps: impl IntoIterator<Item = (&'a str, bool, TileContent)>,
) -> PathHungerSummary {
    let mut steps = steps.into_iter();
    let mut triggered_checks = 0;
    let mut suppressed_passes = 0;
    if let Some((mut prev_area, _, _)) = steps.next() {
        for (area_id, is_room, content) in steps {
            if state.step(prev_area, area_id, is_room, content) {
                triggered_checks += 1;
            } else if !is_room && content == TileContent::HungerCheck {
                suppressed_passes += 1;
            }
            prev_area = area_id;
        }
    }
    PathHungerSummary {
        triggered_checks,
        suppressed_passes,
        final_buffer: state.buffer,
    }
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
    use TileContent::{Empty, EmptyRoom, HungerCheck};

    #[test]
    fn last_room_prefers_current_room_then_valid_save_fields_then_origin() {
        let mut snap = build_demo_expedition();
        let last_room = |snap: &ExpeditionSnapshot| HungerSimState::from_snapshot(snap).last_room;
        snap.retreat_room = Some("rm_c".into());
        snap.last_room_id = Some("rm_b".into());
        assert_eq!(last_room(&snap).as_deref(), Some("rm_b"));

        snap.in_area = "cr_b".into();
        assert_eq!(last_room(&snap).as_deref(), Some("rm_c"));
        snap.retreat_room = Some("cr_b".into());
        assert_eq!(last_room(&snap).as_deref(), Some("rm_b"));
        snap.last_room_id = Some("missing".into());
        snap.map.areas.get_mut("cr_b").unwrap().reversed = true;
        assert_eq!(last_room(&snap).as_deref(), Some("rm_c"));
        snap.map.areas.get_mut("cr_b").unwrap().reversed = false;
        assert_eq!(last_room(&snap).as_deref(), Some("rm_b"));
    }

    #[test]
    fn path_skips_standing_tile_and_rechecks_on_every_pass() {
        let state = HungerSimState::from_snapshot(&build_demo_expedition());
        let check = ("cr_d", false, HungerCheck);
        let doorway = ("cr_d", false, Empty);
        let room_b = ("rm_b", true, EmptyRoom);
        let room_e = ("rm_e", true, EmptyRoom);
        let path = [
            check, doorway, check, // First trigger resets the buffer to 2.
            room_b, check, // Turning back into B costs nothing.
            room_e, check, // One different room, still buffered.
            room_b, check, // Two room entries, same check fires again.
        ];
        assert_eq!(
            simulate_path_hunger(state, path),
            PathHungerSummary {
                triggered_checks: 2,
                suppressed_passes: 2,
                final_buffer: 2,
            }
        );
    }

    #[test]
    fn room_entries_can_go_negative_but_never_trigger_hunger() {
        let mut state = HungerSimState {
            buffer: 0,
            last_room: None,
        };
        assert!(!state.step("cr_a", "rm_a", true, EmptyRoom));
        assert_eq!(state.buffer, 0);
        assert!(!state.step("cr_a", "rm_b", true, HungerCheck));
        assert_eq!(state.buffer, -1);
        state.buffer = i32::MIN;
        assert!(!state.step("cr_b", "rm_c", true, EmptyRoom));
        assert_eq!(state.buffer, i32::MIN);
        assert!(state.step("rm_c", "cr_i", false, HungerCheck));
        assert_eq!(state.buffer, 2);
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
        snap.map.areas.get_mut("cr_d").unwrap().tiles[2].content = Empty;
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
