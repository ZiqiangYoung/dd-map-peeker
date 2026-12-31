use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use super::localization::GameLocalization;
use super::model::ExpeditionSnapshot;

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct RouteTileStep {
    pub area_id: String,
    pub tile_index: usize,
    pub mx: f32,
    pub my: f32,
    pub gx: i32,
    pub gy: i32,
}

#[derive(Debug, Clone, Serialize)]
pub struct RoutePlan {
    pub from_area: String,
    pub to_area: String,
    pub areas: Vec<String>,
    pub tiles: Vec<RouteTileStep>,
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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlanMode {
    FastestQuest,
    SafeMaxProfit,
    #[serde(alias = "bounty")]
    BountyRaid,
}

#[derive(Debug, Clone, Serialize)]
pub struct PlanStep {
    pub area_id: String,
    pub tile_index: usize,
    pub mx: f32,
    pub my: f32,
    pub gx: i32,
    pub gy: i32,
    pub is_room: bool,
    pub is_backtrack: bool,
    pub is_turnaround: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum WaypointKind {
    Quest,
    Boss,
    ExploreRoom,
    CleanseBattle,
    SecretTreasure,
    Treasure,
    Curio,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct LootExpectation {
    pub heirloom: f64,
    pub wealth: f64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum PlannedCurioAction {
    Bare,
    Supply { supply_id: String },
}

#[derive(Debug, Clone, Serialize)]
pub struct PlanWaypoint {
    pub order: usize,
    pub step_index: usize,
    pub area_id: String,
    pub tile_index: usize,
    pub mx: f32,
    pub my: f32,
    pub kind: WaypointKind,
    pub title: String,
    pub detail: String,
    pub expected_loot: LootExpectation,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub planned_curio_action: Option<PlannedCurioAction>,
    pub recommended_supply: Option<String>,
    pub recommended_supply_name: Option<String>,
    pub has_battle: bool,
    pub will_backtrack_after: bool,
    pub return_room_id: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct SupplyUsage {
    pub id: String,
    pub name_zh: String,
    pub needed: usize,
    pub in_stock: i32,
}

#[derive(Debug, Clone, Serialize)]
pub struct AutoRoutePlan {
    pub mode: PlanMode,
    pub mode_name: String,
    pub mode_tagline: String,
    pub summary: String,
    pub completed: bool,
    pub feasible: bool,
    pub start_area: String,
    pub start_tile_index: usize,
    pub steps: Vec<PlanStep>,
    pub waypoints: Vec<PlanWaypoint>,
    pub total_steps: usize,
    pub corridor_steps: usize,
    pub backtrack_steps: usize,
    pub turnaround_count: usize,
    pub rooms_entered: usize,
    pub battles: usize,
    pub extra_battles: usize,
    pub obstacles: usize,
    pub traps: usize,
    pub unscouted_traps: usize,
    pub hunger_checks: usize,
    #[serde(default)]
    pub buffered_hunger_passes: usize,
    pub curios_collected: usize,
    pub expected_loot: LootExpectation,
    pub supplies_needed: Vec<SupplyUsage>,
    pub warnings: Vec<String>,
}

pub fn compute_route_for_snapshot(
    _snap: &ExpeditionSnapshot,
    _to_area: &str,
    _to_tile_index: Option<usize>,
) -> Option<RoutePlan> {
    None
}

pub fn compute_auto_plan_with_loc(
    _snap: &ExpeditionSnapshot,
    _mode: PlanMode,
    _loc: &GameLocalization,
) -> Option<AutoRoutePlan> {
    None
}
