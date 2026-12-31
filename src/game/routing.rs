use serde::{Deserialize, Serialize};

use super::model::ExpeditionSnapshot;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlanMode {
    FastestQuest,
    SafeMaxProfit,
    BountyRaid,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TileRef {
    pub area_id: String,
    pub tile_index: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum TileAction {
    Objective { tile: TileRef },
    Curio { tile: TileRef, supply: Option<String> },
}

#[derive(Debug, Clone, Serialize)]
pub struct RoutePlan {
    pub path: Vec<TileRef>,
    pub actions: Vec<TileAction>,
}

pub fn compute_plan(_snap: &ExpeditionSnapshot, _mode: PlanMode) -> Option<RoutePlan> {
    None
}
