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

    // Hazard count is fixed across all minimum hazard sets.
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
    use crate::game::model::{Knowledge, TileContent::*};
    use crate::game::plan::{PlanMode, RoutePlan, tests::*};

    fn plan(raid: &Raid) -> RoutePlan {
        raid.run(PlanMode::Safe).expect("feasible safe raid")
    }

    #[test]
    fn extra_battle_or_unrevealed_trap_blocks_even_a_room_chest() {
        let mut raid = Raid::new(
            &[Empty, QuestRoom, Battle, Curio],
            &[(0, 1), (0, 2), (2, 3)],
        );
        raid.nodes[3].is_room = true;
        raid.curio(3, "heirloom_chest");
        raid.supply("skeleton_key", 1);
        assert_eq!(path(&plan(&raid)), [0, 1]);
        raid.nodes[2].content = Trap;
        for knowledge in [Knowledge::Unexplored, Knowledge::Hidden] {
            raid.nodes[2].knowledge = knowledge;
            assert_eq!(path(&plan(&raid)), [0, 1]);
        }
        for knowledge in [Knowledge::Scouted, Knowledge::Visited] {
            raid.nodes[2].knowledge = knowledge;
            let result = plan(&raid);
            assert_eq!(path(&result), [0, 1, 0, 2, 3]);
            assert_eq!(
                result.actions,
                [objective(1), loot(3, Some("skeleton_key"))]
            );
        }
    }

    #[test]
    fn compares_all_minimum_threat_sets_and_prefers_heirlooms_to_wealth() {
        let mut raid = Raid::new(
            &[Empty, BattleAndCurio, BattleAndCurio, QuestRoom],
            &[(0, 1), (1, 3), (0, 2), (2, 3)],
        );
        raid.supply("skeleton_key", 1);
        for (chest, stash) in [(1, 2), (2, 1)] {
            raid.curio(chest, "crate");
            raid.curio(stash, "secret_stash");
            let result = plan(&raid);
            assert_eq!(path(&result), [0, chest, 3]);
            assert_eq!(result.actions, [loot(chest, None), objective(3)]);
        }
    }

    #[test]
    fn equal_distance_min_hazard_sets_break_ties_on_the_tile_path() {
        // Both threat sets give the same stop matrix for 0 -> 3.
        let raid = Raid::new(
            &[Empty, Battle, Trap, QuestRoom],
            &[(0, 1), (1, 3), (0, 2), (2, 3)],
        );
        assert_eq!(path(&plan(&raid)), [0, 1, 3]);
    }

    #[test]
    fn shovel_changes_a_detour_to_a_shortcut() {
        let mut raid = Raid::new(
            &[Empty, Obstacle, Empty, Empty, QuestRoom],
            &[(0, 1), (1, 4), (0, 2), (2, 3), (3, 4)],
        );
        assert_eq!(path(&plan(&raid)), [0, 2, 3, 4]);
        raid.supply("shovel", 1);
        assert_eq!(path(&plan(&raid)), [0, 1, 4]);
    }

    #[test]
    fn reserves_the_last_shovel_for_a_mandatory_obstacle() {
        let mut raid = Raid::line(&[Empty, Curio, Obstacle, QuestRoom]);
        raid.curio(1, "shallow_grave");
        for shovels in [0, 1] {
            raid.supply("shovel", shovels);
            assert_eq!(plan(&raid).actions, [objective(3)]);
        }
        raid.supply("shovel", 2);
        assert_eq!(plan(&raid).actions, [loot(1, Some("shovel")), objective(3)]);
    }

    #[test]
    fn coordinates_keys_shovels_antivenom_and_secret_stash_upgrades() {
        let mut raid = Raid::line(&[Empty, Curio, Curio, Obstacle, QuestRoom, SecretTreasure]);
        raid.curio(1, "locked_display_cabinet");
        raid.curio(2, "heirloom_chest");
        raid.nodes[5].is_room = true;
        raid.nodes[5].is_secret = true;
        raid.supply("skeleton_key", 1);
        raid.supply("antivenom", 1);
        raid.supply("shovel", 1);
        assert_eq!(
            plan(&raid).actions,
            [
                loot(1, Some("skeleton_key")),
                loot(2, Some("antivenom")),
                objective(4),
                loot(5, None)
            ]
        );
        raid.supply("shovel", 2);
        assert_eq!(
            plan(&raid).actions,
            [
                loot(1, Some("shovel")),
                loot(2, Some("skeleton_key")),
                objective(4),
                loot(5, None)
            ]
        );
        raid.supply("skeleton_key", 3);
        assert_eq!(
            plan(&raid).actions,
            [
                loot(1, Some("skeleton_key")),
                loot(2, Some("skeleton_key")),
                objective(4),
                loot(5, Some("skeleton_key"))
            ]
        );
    }

    #[test]
    fn ignores_positive_quirks_and_risky_bare_interactions_even_on_the_path() {
        let mut raid = Raid::line(&[Empty, Curio, Curio, Curio, Curio, QuestRoom]);
        for (i, id) in [
            "ancient_coffin",
            "troubling_effigy",
            "suit_of_armor",
            "unlocked_strongbox",
        ]
        .iter()
        .enumerate()
        {
            raid.curio(i + 1, id);
        }
        raid.supply("holy_water", 1);
        assert_eq!(plan(&raid).actions, [objective(5)]);
    }

    #[test]
    fn completed_quest_still_visits_free_loot_rooms() {
        let mut raid = Raid::line(&[Empty, Curio]);
        raid.nodes[1].is_room = true;
        let idle = plan(&raid);
        assert_eq!(path(&idle), [0]);
        assert!(idle.actions.is_empty());
        raid.curio(1, "crate");
        assert_eq!(plan(&raid).actions, [loot(1, None)]);
    }

    #[test]
    fn gather_and_activate_reserve_quest_supplies() {
        check_gather_and_activate(PlanMode::Safe);
    }

    #[test]
    fn cleanse_and_kill_match_different_battles() {
        check_cleanse_and_kill(PlanMode::Safe);
    }

    #[test]
    fn explore_counts_visited_rooms_and_rounds_up() {
        check_exploration(PlanMode::Safe);
    }

    #[test]
    fn missing_start_or_unreachable_goal_has_no_plan() {
        check_invalid_inputs(PlanMode::Safe);
    }

    #[test]
    fn matches_the_minimum_threat_walk_oracle() {
        assert_eq!(check_walk_oracle(PlanMode::Safe, &[&[0, 2, 5]]), 96);
    }
}
