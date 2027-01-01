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

#[cfg(test)]
mod tests {
    use super::plan_fastest_quest;
    use crate::game::model::TileContent::*;
    use crate::game::routing::{PlanMode, RoutePlan, test_support::*};

    fn plan(raid: &Raid) -> RoutePlan {
        raid.run(plan_fastest_quest).expect("feasible fast raid")
    }

    #[test]
    fn skips_optional_ordinary_and_secret_loot_rooms() {
        let mut raid = Raid::new(
            &[EmptyRoom, QuestRoom, Curio, SecretTreasure],
            &[(0, 1), (0, 2), (1, 3)],
        );
        for node in &mut raid.map.nodes {
            node.is_room = true;
        }
        raid.map.nodes[3].is_secret = true;
        raid.curio(2, "heirloom_chest");
        raid.curio(3, "secret_stash");
        raid.supply("skeleton_key", 2);
        let result = plan(&raid);
        assert_eq!(path(&result), [0, 1]);
        assert_eq!(result.actions, [objective(1)]);
    }

    #[test]
    fn takes_corridor_detours_and_counts_a_revisited_room_only_once() {
        let mut raid = Raid::new(
            &[EmptyRoom, Curio, QuestRoom, Empty, Curio],
            &[(0, 1), (1, 2), (1, 3), (3, 4)],
        );
        for i in [0, 1, 2] {
            raid.map.nodes[i].is_room = true;
        }
        raid.curio(1, "sack");
        raid.curio(4, "crate");
        let result = plan(&raid);
        // Taking the branch after the objective is shorter, but the junction
        // room is still visited twice and its sack may only be looted once.
        assert_eq!(path(&result), [0, 1, 2, 1, 3, 4]);
        assert_eq!(result.actions, [loot(1, None), objective(2), loot(4, None)]);
    }

    #[test]
    fn equal_room_routes_choose_heirlooms_across_room_and_hazard_sets() {
        // With plain curios both routes share the empty hazard set. With
        // battles each route is its own one-hazard minimum baseline.
        for content in [Curio, BattleAndCurio] {
            let mut raid = Raid::new(
                &[EmptyRoom, content, content, QuestRoom, Empty],
                &[(0, 1), (1, 3), (0, 2), (2, 4), (4, 3)],
            );
            for i in 0..=3 {
                raid.map.nodes[i].is_room = true;
            }
            raid.supply("skeleton_key", 1);
            for (crate_node, stash) in [(1, 2), (2, 1)] {
                raid.curio(crate_node, "crate");
                raid.curio(stash, "secret_stash");
                let result = plan(&raid);
                assert_eq!(result.actions, [loot(crate_node, None), objective(3)]);
                assert!(!result.path.contains(&tile(stash)));
            }
        }
    }

    #[test]
    fn fewer_rooms_beat_a_shorter_path_with_more_loot() {
        let mut raid = Raid::new(
            &[EmptyRoom, Curio, Empty, Empty, QuestRoom],
            &[(0, 1), (1, 4), (0, 2), (2, 3), (3, 4)],
        );
        for i in [0, 1, 4] {
            raid.map.nodes[i].is_room = true;
        }
        raid.curio(1, "heirloom_chest");
        raid.supply("skeleton_key", 1);
        assert_eq!(path(&plan(&raid)), [0, 2, 3, 4]);
    }

    #[test]
    fn opening_room_subsets_cannot_reopen_blocked_hazards_or_obstacles() {
        let mut raid = Raid::new(
            &[EmptyRoom, Battle, EmptyRoom, EmptyRoom, QuestRoom],
            &[(0, 1), (1, 4), (0, 2), (2, 3), (3, 4)],
        );
        for node in &mut raid.map.nodes {
            node.is_room = true;
        }
        for content in [Battle, Trap, Obstacle] {
            raid.map.nodes[1].content = content;
            assert_eq!(path(&plan(&raid)), [0, 2, 3, 4]);
        }
    }

    #[test]
    fn equal_length_orders_compare_tile_paths_before_objective_indices() {
        let raid = Raid::new(
            &[Empty, QuestRoom, QuestRoom, Empty, Empty],
            &[(0, 3), (3, 2), (0, 4), (4, 1)],
        );
        // Both orders cost six steps. Visiting objective 2 first puts the
        // smaller corridor index 3 before 4 in the actual path.
        let result = plan(&raid);
        assert_eq!(path(&result), [0, 3, 2, 3, 0, 4, 1]);
        assert_eq!(result.actions, [objective(2), objective(1)]);
    }

    #[test]
    fn digs_then_rooms_then_loot_determine_shovel_use() {
        let mut raid = Raid::new(
            &[EmptyRoom, Curio, Obstacle, EmptyRoom, QuestRoom],
            &[(0, 1), (1, 2), (2, 4), (1, 3), (3, 4)],
        );
        for i in [0, 3, 4] {
            raid.map.nodes[i].is_room = true;
        }
        raid.curio(1, "shallow_grave");
        // Without a shovel an extra room avoids a dig. With one shovel the
        // room-saving shortcut outranks opening the grave on the detour.
        assert_eq!(path(&plan(&raid)), [0, 1, 3, 4]);
        raid.supply("shovel", 1);
        let shortcut = plan(&raid);
        assert_eq!(path(&shortcut), [0, 1, 2, 4]);
        assert_eq!(shortcut.actions, [objective(4)]);
        raid.supply("shovel", 2);
        let both = plan(&raid);
        assert_eq!(path(&both), [0, 1, 2, 4]);
        assert_eq!(both.actions, [loot(1, Some("shovel")), objective(4)]);
    }

    #[test]
    fn completed_quest_can_loot_start_and_corridor_but_no_new_rooms() {
        let mut raid = Raid::line(&[Curio, Curio, Curio]);
        raid.map.nodes[0].is_room = true;
        raid.map.nodes[2].is_room = true;
        raid.curio(2, "crate");
        let idle = plan(&raid);
        assert_eq!(path(&idle), [0]);
        assert!(idle.actions.is_empty());
        raid.curio(0, "crate");
        raid.curio(1, "sack");
        let result = plan(&raid);
        assert_eq!(path(&result), [0, 1]);
        assert_eq!(result.actions, [loot(0, None), loot(1, None)]);
    }

    #[test]
    fn gather_and_activate_reserve_quest_supplies() {
        check_gather_and_activate(plan_fastest_quest);
    }

    #[test]
    fn cleanse_and_kill_match_different_battles() {
        check_cleanse_and_kill(plan_fastest_quest);
    }

    #[test]
    fn explore_counts_visited_rooms_and_rounds_up() {
        check_exploration(plan_fastest_quest);
    }

    #[test]
    fn missing_start_or_unreachable_goal_has_no_plan() {
        check_invalid_inputs(plan_fastest_quest);
    }

    #[test]
    fn matches_the_walk_oracle_across_room_layouts() {
        let layouts: &[&[usize]] = &[&[0, 2, 5], &[1, 3, 4], &[0, 1, 2, 4, 5]];
        assert_eq!(check_walk_oracle(PlanMode::FastestQuest, layouts), 288);
    }
}
