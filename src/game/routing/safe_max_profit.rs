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

#[cfg(test)]
mod tests {
    use super::plan_safe_max_profit;
    use crate::game::model::{Knowledge, TileContent::*};
    use crate::game::routing::{PlanMode, RoutePlan, test_support::*};

    fn plan(raid: &Raid) -> RoutePlan {
        raid.run(plan_safe_max_profit).expect("feasible safe raid")
    }

    #[test]
    fn extra_battle_or_unrevealed_trap_blocks_even_a_room_chest() {
        let mut raid = Raid::new(
            &[Empty, QuestRoom, Battle, Curio],
            &[(0, 1), (0, 2), (2, 3)],
        );
        raid.map.nodes[3].is_room = true;
        raid.curio(3, "heirloom_chest");
        raid.supply("skeleton_key", 1);
        assert_eq!(path(&plan(&raid)), [0, 1]);
        raid.map.nodes[2].content = Trap;
        for knowledge in [Knowledge::Unexplored, Knowledge::Hidden] {
            raid.map.nodes[2].knowledge = knowledge;
            assert_eq!(path(&plan(&raid)), [0, 1]);
        }
        for knowledge in [Knowledge::Scouted, Knowledge::Visited] {
            raid.map.nodes[2].knowledge = knowledge;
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
    fn equal_distance_baselines_break_ties_on_the_tile_path() {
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
        raid.map.nodes[5].is_room = true;
        raid.map.nodes[5].is_secret = true;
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
        raid.map.nodes[1].is_room = true;
        let idle = plan(&raid);
        assert_eq!(path(&idle), [0]);
        assert!(idle.actions.is_empty());
        raid.curio(1, "crate");
        assert_eq!(plan(&raid).actions, [loot(1, None)]);
    }

    #[test]
    fn gather_and_activate_reserve_quest_supplies() {
        check_gather_and_activate(plan_safe_max_profit);
    }

    #[test]
    fn cleanse_and_kill_match_different_battles() {
        check_cleanse_and_kill(plan_safe_max_profit);
    }

    #[test]
    fn explore_counts_visited_rooms_and_rounds_up() {
        check_exploration(plan_safe_max_profit);
    }

    #[test]
    fn missing_start_or_unreachable_goal_has_no_plan() {
        check_invalid_inputs(plan_safe_max_profit);
    }

    #[test]
    fn matches_the_minimum_threat_walk_oracle() {
        assert_eq!(
            check_walk_oracle(PlanMode::SafeMaxProfit, &[&[0, 2, 5]]),
            96
        );
    }
}
