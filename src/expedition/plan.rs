mod bounty;
mod fastest;
mod loot;
mod problem;
mod safe;
mod search;
#[cfg(test)]
mod tests;

use serde::{Deserialize, Serialize};

use super::{Expedition, TilePos};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlanMode {
    Fastest,
    Safe,
    Bounty,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum TileAction {
    Objective {
        pos: TilePos,
    },
    Curio {
        pos: TilePos,
        #[serde(skip_serializing_if = "Option::is_none")]
        supply: Option<String>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RoutePlan {
    pub path: Vec<TilePos>,
    pub actions: Vec<TileAction>,
}

impl PlanMode {
    /// Returns `None` if the party cannot be located or the quest is unreachable.
    pub fn plan(self, expedition: &Expedition) -> Option<RoutePlan> {
        let problem = problem::Problem::from_expedition(expedition)?;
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
