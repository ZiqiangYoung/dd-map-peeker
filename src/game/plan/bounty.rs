//! Trade extra hazards for loot, checking the threshold again on the actual walk.

use std::cmp::Reverse;
use std::collections::BTreeMap;

use super::RoutePlan;
use super::problem::{CurioPick, MinHazardSet, Problem};
use super::search::{
    Allocation, MinSet, Tree, Trip, WalkScore, best_order, subsets, visit_assignments,
};

struct Gate<'a> {
    units: usize,
    trees: Vec<&'a Tree>,
}

impl<'a> Gate<'a> {
    fn new(all: &'a [MinHazardSet], allowed: &[bool], count: usize) -> Self {
        let mut trees: Vec<_> = all
            .iter()
            .filter(|m| m.hazards.iter().all(|&i| allowed[i]))
            .map(|m| &m.tree)
            .collect();
        if trees.is_empty() {
            trees.extend(all.iter().map(|m| &m.tree));
        }
        Self {
            units: 2 * (count - all[0].hazards.len()),
            trees,
        }
    }

    fn passes(&self, problem: &Problem, picks: &[CurioPick]) -> bool {
        self.units == 0
            || self.trees.iter().any(|tree| {
                let mut units = 0;
                for &CurioPick { node: i, .. } in picks {
                    if !tree.reaches(i) {
                        units += if problem.nodes[i].is_room { 2 } else { 1 };
                    }
                }
                units >= self.units
            })
    }
}

// Stage 1. Every feasible assignment includes the choice to skip each curio.
fn allocations(problem: &Problem) -> Vec<Allocation> {
    let all = &problem.min_hazard_sets;
    let inventory = &problem.inventory;
    let mut stock = inventory.amounts.clone();
    let mut picks = Vec::with_capacity(inventory.curios.len());
    let mut best = MinSet::default();
    // Both subset loops overwrite their entire part of the mask before use.
    let mut allowed = all[0].allowed.clone();
    subsets(&problem.hazards, &mut allowed, 0, &mut |mask, hazards| {
        if hazards < all[0].hazards.len() {
            return;
        }
        let gate = Gate::new(all, mask, hazards);
        subsets(&problem.obstacles, mask, 0, &mut |mask, obstacles| {
            let tree = problem.bfs(problem.start, mask);
            if !problem.feasible(&tree) {
                return;
            }
            let hazards_reachable = problem.hazards.iter().all(|&i| !mask[i] || tree.reaches(i));
            visit_assignments(
                inventory,
                &tree,
                &mut stock,
                &mut picks,
                |shovels_left, picks, loot| {
                    // Only a reachable H can be the actual encounter set of a walk.
                    if !gate.passes(problem, picks) || !hazards_reachable {
                        return;
                    }
                    let hand_digs = obstacles.saturating_sub(shovels_left);
                    best.push_with((hand_digs, Reverse(loot), hazards), || {
                        Allocation::new(mask, obstacles, shovels_left, picks, loot)
                    });
                },
            );
        });
    });
    best.into_values()
}

fn checked_walk(problem: &Problem, config: &Allocation, path: Vec<usize>) -> Option<WalkScore> {
    let (walk, seen) = WalkScore::evaluate(problem, config, path, ());
    Gate::new(&problem.min_hazard_sets, &seen, walk.hazards)
        .passes(problem, &config.picks)
        .then_some(walk)
}

pub(super) fn solve(problem: &Problem) -> RoutePlan {
    let winners = allocations(problem);
    let mut jobs = BTreeMap::new();
    for config in &winners {
        problem.visit_objective_sets(&config.allowed, |objectives| {
            let trip = Trip::new(problem, &config.allowed, objectives, &config.picks, []);
            let key = (objectives.to_vec(), &config.picks, trip.distances());
            jobs.entry(key).or_insert_with(Vec::new).push(config);
        });
    }

    let mut best = None;
    for ((objectives, picks, distances), configs) in jobs {
        // Try the first minimum-obstacle configuration for this matrix.
        // Keep every configuration for the exact-H fallback.
        let config = configs.iter().min_by_key(|c| c.obstacles).unwrap();
        let trip = Trip::new(problem, &config.allowed, &objectives, picks, []);
        let order = best_order(&distances, trip.stops.len());
        let walk = checked_walk(problem, config, trip.path(&order)).or_else(|| {
            // A shortest walk can omit a hazard and thereby change which
            // minimum hazard sets qualify. Realize each H exactly by adding
            // its hazards and enumerating the enlarged orders.
            configs
                .into_iter()
                .filter_map(|config| {
                    let hazards = problem
                        .hazards
                        .iter()
                        .copied()
                        .filter(|&i| config.allowed[i]);
                    let exact = Trip::new(problem, &config.allowed, &objectives, picks, hazards);
                    let order = best_order(&exact.distances(), exact.stops.len());
                    checked_walk(problem, config, exact.path(&order))
                })
                .min()
        });
        if let Some(walk) = walk {
            let route = (walk, objectives, picks);
            if best.as_ref().is_none_or(|previous| &route < previous) {
                best = Some(route);
            }
        }
    }
    let (walk, objectives, picks) =
        best.expect("a feasible allocation admits an exact hazard tour");
    problem.route(&walk.path, &objectives, picks)
}

#[cfg(test)]
mod tests {
    use crate::game::model::{Knowledge, TileContent::*};
    use crate::game::plan::{
        PlanMode, RoutePlan,
        tests::{Raid, loot, objective, path, tile},
    };

    impl Raid<'_> {
        fn solve(&self) -> Option<RoutePlan> {
            self.run(PlanMode::Bounty)
        }

        fn plan(&self) -> RoutePlan {
            self.solve().expect("feasible raid")
        }
    }

    #[test]
    fn heirlooms_take_the_only_key_even_over_premium_secret_loot() {
        let mut raid = Raid::line(&[Empty, SecretTreasure, Curio]);
        raid.curio(2, "heirloom_chest");
        raid.supply("skeleton_key", 1);
        raid.supply("antivenom", 1);
        // Spending the key on the chest adds only one heirloom roll, while
        // spending it on the stash would add nine wealth units.
        assert_eq!(
            raid.plan().actions,
            [loot(1, None), loot(2, Some("skeleton_key"))]
        );
    }

    #[test]
    fn side_effects_neither_generate_actions_nor_subsidize_battles() {
        let mut raid = Raid::line(&[Empty, Empty, Curio, Curio, Curio, Curio, Curio, Curio]);
        raid.supply("holy_water", 1);
        for (i, id) in [
            "ancient_coffin",
            "suit_of_armor",
            "troubling_effigy",
            "heirloom_chest",
            "unlocked_strongbox",
            "crate",
        ]
        .iter()
        .enumerate()
        {
            raid.curio(i + 2, id);
        }
        assert_eq!(raid.plan().actions, [loot(7, None)]);
        raid.nodes[1].content = Battle;
        assert_eq!(path(&raid.plan()), [0]);
        assert!(raid.plan().actions.is_empty());
    }

    #[test]
    fn only_unrevealed_traps_cost_a_hazard() {
        let mut raid = Raid::line(&[Empty, Trap, Curio]);
        raid.curio(2, "crate");
        for knowledge in [Knowledge::Unexplored, Knowledge::Hidden] {
            raid.nodes[1].knowledge = knowledge;
            assert_eq!(path(&raid.plan()), [0]);
        }
        for knowledge in [Knowledge::Scouted, Knowledge::Visited] {
            raid.nodes[1].knowledge = knowledge;
            assert_eq!(path(&raid.plan()), [0, 1, 2]);
        }
    }

    #[test]
    fn one_extra_battle_needs_one_room_or_two_corridor_interactions() {
        let mut raid = Raid::line(&[Empty, Battle, Curio, Curio]);
        raid.curio(2, "crate");
        assert_eq!(path(&raid.plan()), [0]);
        raid.nodes[2].is_room = true;
        assert_eq!(raid.plan().actions, [loot(2, None)]);
        raid.nodes[2].is_room = false;
        raid.curio(3, "sack");
        assert_eq!(raid.plan().actions, [loot(2, None), loot(3, None)]);
        raid.nodes[2].curio_id = None;
        raid.nodes[3].is_room = true;
        raid.nodes[3].is_secret = true;
        raid.nodes[3].content = SecretTreasure;
        raid.nodes[3].curio_id = None;
        assert_eq!(raid.plan().actions, [loot(3, None)]);
    }

    #[test]
    fn extra_hazards_share_the_threshold_across_branches() {
        let mut raid = Raid::new(
            &[Empty, Battle, Curio, Curio, Battle, Curio],
            &[(0, 1), (1, 2), (2, 3), (0, 4), (4, 5)],
        );
        for i in [2, 3] {
            raid.nodes[i].is_room = true;
            raid.curio(i, "sack");
        }
        raid.curio(5, "crate");
        let plan = raid.plan();
        assert_eq!(plan.actions.len(), 3);
        for i in [2, 3, 5] {
            assert!(plan.actions.contains(&loot(i, None)));
        }
        // Removing the first battle makes both rooms free, so they can no
        // longer cover the deficit on the second branch.
        raid.nodes[1].content = Empty;
        let free = raid.plan();
        assert_eq!(free.actions, [loot(2, None), loot(3, None)]);
        assert!(!free.path.contains(&tile(4)));
    }

    #[test]
    fn unavailable_supplies_leave_a_locked_room_below_threshold() {
        let mut raid = Raid::line(&[Empty, Battle, Curio]);
        raid.nodes[2].is_room = true;
        raid.curio(2, "heirloom_chest");
        assert_eq!(path(&raid.plan()), [0]);
        raid.supply("antivenom", 1);
        assert_eq!(raid.plan().actions, [loot(2, Some("antivenom"))]);
    }

    #[test]
    fn alternative_route_can_exclude_the_only_minimum_hazard_set() {
        let mut raid = Raid::new(
            &[Empty, Battle, BattleAndCurio, Battle, QuestRoom],
            &[(0, 1), (1, 4), (0, 2), (2, 3), (3, 4)],
        );
        raid.curio(2, "crate");
        raid.nodes[2].is_room = true;
        let plan = raid.plan();
        assert_eq!(path(&plan), [0, 2, 3, 4]);
        assert_eq!(plan.actions, [loot(2, None), objective(4)]);
    }

    #[test]
    fn actual_walk_must_visit_the_min_hazard_set_that_justifies_extra_hazards() {
        // Both 1 and 2 can reach the goal alone. Rooms 5 and 6 are free
        // relative to 2. To also take corridor 7 the walk must include 1,
        // even though a shortest walk between the stops would omit it.
        let mut raid = Raid::new(
            &[
                Empty,
                Battle,
                Battle,
                Obstacle,
                QuestRoom,
                Curio,
                Curio,
                BattleAndCurio,
            ],
            &[
                (0, 1),
                (1, 3),
                (3, 4),
                (0, 2),
                (2, 4),
                (2, 5),
                (2, 6),
                (2, 7),
            ],
        );
        for i in 5..=7 {
            raid.curio(i, "crate");
            raid.nodes[i].is_room = i != 7;
        }
        let plan = raid.plan();
        assert_eq!(plan.actions.len(), 4);
        assert!(plan.path.contains(&tile(1)));
        assert!(!plan.path.contains(&tile(3)));
        assert_eq!(plan.path.len() - 1, 10);
    }

    #[test]
    fn keys_shovels_and_antivenom_are_allocated_jointly() {
        for id in ["locked_display_cabinet", "locked_sarcophagus"] {
            let mut raid = Raid::line(&[Empty, Curio, Curio, Empty, QuestRoom]);
            raid.curio(1, id);
            raid.curio(2, "heirloom_chest");
            raid.supply("shovel", 1);
            raid.supply("skeleton_key", 1);
            raid.supply("antivenom", 1);
            assert_eq!(
                raid.plan().actions,
                [
                    loot(1, Some("shovel")),
                    loot(2, Some("skeleton_key")),
                    objective(4)
                ]
            );
            raid.nodes[3].content = Obstacle;
            assert_eq!(
                raid.plan().actions,
                [
                    loot(1, Some("skeleton_key")),
                    loot(2, Some("antivenom")),
                    objective(4)
                ]
            );
        }
    }

    #[test]
    fn shortest_route_wins_only_after_hand_digs_are_minimized() {
        let mut raid = Raid::new(
            &[Empty, Obstacle, Empty, Empty, QuestRoom],
            &[(0, 1), (1, 4), (0, 2), (2, 3), (3, 4)],
        );
        assert_eq!(path(&raid.plan()), [0, 2, 3, 4]);
        raid.supply("shovel", 1);
        assert_eq!(path(&raid.plan()), [0, 1, 4]);
        raid.nodes[3].content = Obstacle;
        raid.supply("shovel", 0);
        assert_eq!(path(&raid.plan()), [0, 1, 4]);
    }

    #[test]
    fn mandatory_obstacle_takes_precedence_over_a_shovel_only_curio() {
        let mut raid = Raid::line(&[Empty, Curio, Obstacle, QuestRoom]);
        raid.curio(1, "shallow_grave");
        raid.supply("shovel", 1);
        assert_eq!(raid.plan().actions, [objective(3)]);
        raid.supply("shovel", 2);
        assert_eq!(raid.plan().actions, [loot(1, Some("shovel")), objective(3)]);
    }

    #[test]
    fn equal_length_routes_prefer_fewer_obstacles() {
        let mut raid = Raid::new(
            &[Empty, Obstacle, Empty, QuestRoom],
            &[(0, 1), (1, 3), (0, 2), (2, 3)],
        );
        raid.supply("shovel", 1);
        assert_eq!(path(&raid.plan()), [0, 2, 3]);
    }

    #[test]
    fn hunger_and_mid_corridor_backtracking_cost_only_steps() {
        let mut raid = Raid::new(
            &[
                Empty, Empty, QuestRoom, Empty, Empty, QuestRoom, Empty, Empty, Empty, Empty,
            ],
            &[
                (0, 1),
                (1, 2),
                (1, 3),
                (3, 4),
                (4, 5),
                (2, 6),
                (6, 7),
                (7, 8),
                (8, 9),
                (9, 5),
            ],
        );
        for content in [Empty, HungerCheck] {
            raid.nodes[1].content = content;
            let plan = raid.plan();
            assert_eq!(path(&plan), [0, 1, 2, 1, 3, 4, 5]);
            assert_eq!(plan.actions, [objective(2), objective(5)]);
        }
    }

    #[test]
    fn quest_supplies_are_reserved_before_optional_loot_and_obstacles() {
        let mut raid = Raid::line(&[Empty, Curio, Curio, QuestRoom, Curio]);
        raid.quest_type = "activate";
        raid.curio(1, "cc_hive");
        raid.curio(2, "cc_hive_quest");
        raid.nodes[2].curio_is_quest = true;
        raid.nodes[2].curio_quest_supply = Some("torch");
        raid.nodes[3].curio_quest_supply = Some("shovel");
        raid.curio(4, "shallow_grave");
        raid.supply("shovel", 1);
        for torches in [0, 1] {
            raid.supply("torch", torches);
            assert_eq!(raid.plan().actions, [objective(2), objective(3)]);
        }
        raid.supply("torch", 2);
        assert_eq!(
            raid.plan().actions,
            [loot(1, Some("torch")), objective(2), objective(3)]
        );

        let mut detour = Raid::new(
            &[Empty, Obstacle, Empty, Empty, QuestRoom],
            &[(0, 1), (1, 4), (0, 2), (2, 3), (3, 4)],
        );
        detour.nodes[4].curio_quest_supply = Some("shovel");
        detour.supply("shovel", 1);
        assert_eq!(path(&detour.plan()), [0, 2, 3, 4]);
        detour.supply("shovel", 2);
        assert_eq!(path(&detour.plan()), [0, 1, 4]);
    }

    #[test]
    fn revisiting_the_start_never_charges_a_hazard_or_an_obstacle() {
        for start in [Battle, Trap, Obstacle] {
            let raid = Raid::new(&[start, QuestRoom, QuestRoom], &[(0, 1), (0, 2)]);
            let problem = raid.problem().unwrap();
            assert!(problem.hazards.is_empty());
            assert!(problem.obstacles.is_empty());
            let plan = raid.plan();
            assert_eq!(path(&plan), [0, 1, 0, 2]);
            assert_eq!(plan.actions, [objective(1), objective(2)]);
        }
    }

    #[test]
    fn cleanse_targets_only_nonsecret_room_battles_and_orders_actions() {
        let mut raid = Raid::line(&[Battle, Battle, Battle, BattleAndCurio, EmptyRoom]);
        raid.quest_type = "cleanse";
        for i in [0, 2, 3, 4] {
            raid.nodes[i].is_room = true;
        }
        raid.nodes[2].is_secret = true;
        raid.curio(3, "crate");
        assert_eq!(
            raid.plan().actions,
            [objective(0), objective(3), loot(3, None)]
        );
    }

    #[test]
    fn kill_and_plot_goals_accept_flags_and_matching_encounters_only_in_battles() {
        let mut raid = Raid::line(&[Empty, QuestRoom, Battle, Empty, Battle, BossBattle]);
        raid.goal_ids = vec!["kill_drowned_crew".into()];
        let monsters = ["drowned_captain_B".into()];
        for i in [3, 4] {
            raid.nodes[i].encounter_monster_ids = &monsters;
        }
        for kind in ["kill_boss", "plot_quest"] {
            raid.quest_type = kind;
            assert_eq!(raid.plan().actions, [objective(4), objective(5)]);
        }
        raid.nodes[5].is_boss = false;
        assert_eq!(raid.plan().actions, [objective(4)]);
        raid.goal_ids.clear();
        assert_eq!(raid.plan().actions, [objective(1)]);
    }

    #[test]
    fn exploration_counts_start_and_visited_rooms_and_picks_the_nearest_subset() {
        // Ten ordinary rooms. Start plus six visited leave two to choose.
        let mut raid = Raid::line(&[EmptyRoom; 11]);
        for (i, node) in raid.nodes.iter_mut().enumerate() {
            node.is_room = true;
            node.is_secret = i == 1;
            if (2..=7).contains(&i) {
                node.knowledge = Knowledge::Visited;
            }
        }
        raid.nodes[8].content = Curio;
        raid.curio(8, "crate");
        for kind in ["explore", "unknown"] {
            raid.quest_type = kind;
            let plan = raid.plan();
            assert_eq!(plan.actions, [objective(8), loot(8, None), objective(9)]);
            assert_eq!(plan.path.last(), Some(&tile(9)));
        }
    }

    #[test]
    fn completed_quest_still_loots_and_missing_targets_or_start_return_none() {
        let mut raid = Raid::line(&[Empty, Curio]);
        let idle = raid.plan();
        assert_eq!(path(&idle), [0]);
        assert!(idle.actions.is_empty());
        raid.curio(1, "crate");
        assert_eq!(raid.plan().actions, [loot(1, None)]);
        raid.start = None;
        assert!(raid.solve().is_none());
        raid.start = Some(99);
        assert!(raid.solve().is_none());

        let mut disconnected = Raid::new(&[Empty, QuestRoom], &[]);
        assert!(disconnected.solve().is_none());
        disconnected.quest_type = "explore";
        for node in &mut disconnected.nodes {
            node.is_room = true;
        }
        assert!(disconnected.solve().is_none());
    }

    mod oracle {
        use crate::game::plan::{PlanMode, tests::check_walk_oracle};

        #[test]
        fn matches_every_metric_of_exhaustive_walks_and_interactions() {
            assert_eq!(check_walk_oracle(PlanMode::Bounty, &[&[2]]), 96);
        }
    }
}
