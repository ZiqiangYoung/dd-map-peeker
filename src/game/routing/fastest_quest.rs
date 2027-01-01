//! Within the minimum threat sets, minimize hand digging and distinct rooms
//! before maximizing loot. Corridor detours do not add rooms.

use super::curio_loot::CurioLoot;
use super::search::{BaselinePlans, Inventory, Problem, baselines, resolve_start, subsets};
use super::{MapTopology, PartyPosition, PartyState, QuestGoal, RoutePlan};

pub(super) fn plan_fastest_quest(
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
    let start_rooms = usize::from(map.nodes[problem.start].is_room);

    for mut baseline in all {
        subsets(
            &problem.obstacles,
            &mut baseline.allowed,
            0,
            &mut |mask, obstacles| {
                if !problem.feasible(&problem.bfs(problem.start, mask)) {
                    return;
                }
                // Only toggle rooms already open under this hazard/obstacle mask.
                // The last subset includes all of them, restoring the outer mask.
                let open_rooms: Vec<_> = map
                    .nodes
                    .iter()
                    .enumerate()
                    .filter_map(|(i, node)| {
                        (i != problem.start && node.is_room && mask[i]).then_some(i)
                    })
                    .collect();
                subsets(&open_rooms, mask, 0, &mut |allowed, rooms| {
                    let tree = problem.bfs(problem.start, allowed);
                    if problem.feasible(&tree)
                        && open_rooms.iter().all(|&i| !allowed[i] || tree.reaches(i))
                    {
                        plans.enumerate(allowed, &tree, obstacles, Some(rooms + start_rooms));
                    }
                });
            },
        );
    }
    plans.finish(&problem)
}
