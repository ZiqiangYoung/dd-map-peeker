//! Maximize loot after minimizing threats and hand digging.

use std::cmp::Reverse;

use super::RoutePlan;
use super::problem::Problem;
use super::search::{Allocation, MinSet, solve_tours, subsets, visit_assignments};

pub(super) fn solve(problem: &Problem) -> RoutePlan {
    let inventory = &problem.inventory;
    let mut stock = inventory.amounts.clone();
    let mut picks = Vec::with_capacity(inventory.curios.len());
    let mut best = MinSet::default();

    for hazard_set in &problem.min_hazard_sets {
        let mut allowed = hazard_set.allowed.clone();
        subsets(
            &problem.obstacles,
            &mut allowed,
            0,
            &mut |mask, obstacles| {
                let tree = problem.bfs(problem.start, mask);
                if !problem.feasible(&tree) {
                    return;
                }
                visit_assignments(
                    inventory,
                    &tree,
                    &mut stock,
                    &mut picks,
                    |shovels_left, picks, loot| {
                        let hand_digs = obstacles.saturating_sub(shovels_left);
                        best.push_with((hand_digs, Reverse(loot)), || {
                            Allocation::new(mask, obstacles, shovels_left, picks, loot)
                        });
                    },
                );
            },
        );
    }

    solve_tours(problem, &best.into_values(), |i, mask| problem.bfs(i, mask))
}

#[cfg(test)]
mod tests {
    use crate::expedition::TileContent::*;
    use crate::expedition::plan::{PlanMode, tests::*};

    #[test]
    fn coordinates_keys_shovels_antivenom_and_secret_stash_upgrades() {
        let mut raid = Raid::new(
            &[Empty, Curio, Curio, Obstacle, QuestRoom, SecretTreasure],
            &[(0, 1), (1, 2), (2, 3), (3, 4), (4, 5)],
        );
        raid.curio(1, "locked_display_cabinet");
        raid.curio(2, "heirloom_chest");
        raid.nodes[5].is_room = true;
        raid.nodes[5].is_secret = true;
        raid.supply("skeleton_key", 1);
        raid.supply("antivenom", 1);
        raid.supply("shovel", 1);
        assert_eq!(
            raid.run(PlanMode::Safe).unwrap().actions,
            [
                loot(1, Some("skeleton_key")),
                loot(2, Some("antivenom")),
                objective(4),
                loot(5, None),
            ]
        );
    }

    #[test]
    fn matches_the_minimum_threat_walk_oracle() {
        assert_eq!(check_walk_oracle(PlanMode::Safe, &[&[0, 2, 5]]), 96);
    }
}
