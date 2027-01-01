//! Maximize loot after minimizing threats and hand digging.

use super::curio_loot::CurioLoot;
use super::search::{BaselinePlans, Inventory, Problem, baselines, resolve_start, subsets};
use super::{MapTopology, PartyPosition, PartyState, QuestGoal, RoutePlan};

pub(super) fn plan_safe_max_profit(
    map: &MapTopology,
    quest: &QuestGoal,
    position: &PartyPosition,
    party: &PartyState,
) -> Option<RoutePlan> {
    let problem = Problem::new(map, quest, resolve_start(map, position)?);
    let all = baselines(&problem);
    all.first()?;
    let loot = CurioLoot::new(map, quest, party);
    let mut plans = BaselinePlans::new(Inventory::new(&problem, party, &loot));

    for mut baseline in all {
        subsets(
            &problem.obstacles,
            &mut baseline.allowed,
            0,
            &mut |mask, obstacles| {
                let tree = problem.bfs(problem.start, mask);
                if problem.feasible(&tree) {
                    plans.enumerate(mask, &tree, obstacles, None);
                }
            },
        );
    }
    plans.finish(&problem)
}
