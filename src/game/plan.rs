mod bounty;
mod fastest;
mod loot;
mod problem;
mod safe;
mod search;
#[cfg(test)]
mod tests;

use serde::{Deserialize, Serialize};

use super::model::ExpeditionSnapshot;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PlanMode {
    #[serde(rename = "fastest_quest")]
    Fastest,
    #[serde(rename = "safe_max_profit")]
    Safe,
    #[serde(rename = "bounty_raid")]
    Bounty,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
pub struct TileRef {
    pub area_id: String,
    pub tile_index: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum TileAction {
    Objective {
        tile: TileRef,
    },
    Curio {
        tile: TileRef,
        supply: Option<String>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RoutePlan {
    pub path: Vec<TileRef>,
    pub actions: Vec<TileAction>,
}

impl PlanMode {
    /// Returns no plan if the party cannot be located or the quest is unreachable.
    pub fn plan(self, snapshot: &ExpeditionSnapshot) -> Option<RoutePlan> {
        let problem = problem::Problem::from_snapshot(snapshot)?;
        Some(self.solve(&problem))
    }

    fn solve(self, problem: &problem::Problem) -> RoutePlan {
        match self {
            Self::Fastest => fastest::solve(problem),
            Self::Safe => safe::solve(problem),
            Self::Bounty => bounty::solve(problem),
        }
    }
}
