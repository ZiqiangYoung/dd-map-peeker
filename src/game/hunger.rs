//! Hunger along a specific path.
use crate::game::model::{AreaKind, ExpeditionSnapshot, TileContent};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HungerSimState {
    pub buffer: i32,
    pub last_room: Option<String>,
}

impl HungerSimState {
    pub fn from_snapshot(snap: &ExpeditionSnapshot) -> Self {
        let current = snap.map.area(&snap.in_area);
        let origin = current.and_then(|area| {
            let (a, b) = area.endpoints.as_ref()?;
            Some(if area.reversed { b } else { a })
        });
        let last_room = [
            Some(&snap.in_area),
            snap.retreat_room.as_ref(),
            snap.last_room_id.as_ref(),
            origin,
        ]
        .into_iter()
        .flatten()
        .find(|id| snap.map.area(id).is_some_and(|a| a.kind == AreaKind::Room))
        .cloned();

        Self {
            buffer: snap.hunger_room_buffer,
            last_room,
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

/// Map risk annotation is temporarily disabled.
pub fn annotate_map_hunger_risk(_snap: &mut ExpeditionSnapshot) {}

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
}
