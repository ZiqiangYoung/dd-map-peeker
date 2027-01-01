//! Exhaustive reference planner for an undirected MapTopology. Separate the
//! order-independent objectives from the factorial visit-order enumeration.

use std::cmp::Reverse;
use std::collections::BTreeMap;

use super::curio_loot::{CurioLoot, LootValue};
use super::search::{
    Baseline, Interaction, Inventory, Problem, Tree, Trip, baselines, best_order, build_route_plan,
    combinations, enumerate_curios, resolve_start, subsets,
};
use super::{MapTopology, PartyPosition, PartyState, QuestGoal, RoutePlan};

struct Gate<'a> {
    units: usize,
    trees: Vec<&'a Tree>,
}

impl<'a> Gate<'a> {
    fn new(all: &'a [Baseline], allowed: &[bool], count: usize) -> Self {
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

    fn passes(&self, map: &MapTopology, taken: &[Interaction]) -> bool {
        self.units == 0
            || self.trees.iter().any(|tree| {
                let mut units = 0;
                for &(i, _) in taken {
                    if !tree.reaches(i) {
                        units += if map.nodes[i].is_room { 2 } else { 1 };
                    }
                }
                units >= self.units
            })
    }
}

// Smaller scores win. The first four priorities depend only on the visited
// sets and the assignment, so all ties proceed to the permutation stage.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Score {
    hand_digs: usize,
    loot: Reverse<LootValue>,
    hazards: usize,
}

struct Winner {
    allowed: Vec<bool>,
    obstacles: usize,
    taken: Vec<Interaction>,
    remaining_shovels: usize,
}

#[derive(Default)]
struct Winners {
    best: Option<Score>,
    configs: Vec<Winner>,
}

impl Winners {
    fn record(
        &mut self,
        score: Score,
        allowed: &[bool],
        obstacles: usize,
        taken: &[Interaction],
        remaining_shovels: usize,
    ) {
        if self.best.is_none_or(|best| score < best) {
            self.best = Some(score);
            self.configs.clear();
        }
        if self.best == Some(score) {
            self.configs.push(Winner {
                allowed: allowed.to_vec(),
                obstacles,
                taken: taken.to_vec(),
                remaining_shovels,
            });
        }
    }
}

// Stage 1. Every feasible assignment includes the choice to skip each curio.
fn allocations(problem: &Problem, all: &[Baseline], mut inventory: Inventory) -> Winners {
    // Both subset loops overwrite their entire part of the mask before use.
    let mut allowed = all[0].allowed.clone();
    let mut winners = Winners::default();
    let mut taken = Vec::with_capacity(inventory.curios.len());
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
            let curios: Vec<_> = inventory
                .curios
                .iter()
                .filter(|c| tree.reaches(c.node))
                .collect();
            let hazards_reachable = problem.hazards.iter().all(|&i| !mask[i] || tree.reaches(i));
            enumerate_curios(
                &curios,
                &mut inventory.amounts,
                &mut taken,
                LootValue::default(),
                &mut |stock, taken, value| {
                    // Only a reachable H can be the actual encounter set of a walk.
                    if !gate.passes(problem.map, taken) || !hazards_reachable {
                        return;
                    }
                    let remaining_shovels = stock[inventory.shovel];
                    let score = Score {
                        hand_digs: obstacles.saturating_sub(remaining_shovels),
                        loot: Reverse(value),
                        hazards,
                    };
                    winners.record(score, mask, obstacles, taken, remaining_shovels);
                },
            );
        });
    });
    winners
}

// Derived ordering compares all seven priorities, then node indices,
// objective indices and (node, supply) pairs for deterministic ties.
#[derive(PartialEq, Eq, PartialOrd, Ord)]
struct Route {
    score: Score,
    steps: usize,
    obstacles: usize,
    supplies: usize,
    path: Vec<usize>,
    objectives: Vec<usize>,
    taken: Vec<Interaction>,
}

impl Route {
    fn evaluate(
        problem: &Problem,
        all: &[Baseline],
        winner: &Winner,
        loot: Reverse<LootValue>,
        objectives: &[usize],
        path: Vec<usize>,
    ) -> Option<Self> {
        let mut seen = vec![false; problem.map.nodes.len()];
        for &i in &path {
            seen[i] = true;
        }
        let hazards = problem.hazards.iter().filter(|&&i| seen[i]).count();
        let obstacles = problem.obstacles.iter().filter(|&&i| seen[i]).count();
        if !Gate::new(all, &seen, hazards).passes(problem.map, &winner.taken) {
            return None;
        }
        let hand_digs = obstacles.saturating_sub(winner.remaining_shovels);
        // Reserved objective supplies are constant across every plan.
        let supplies =
            obstacles - hand_digs + winner.taken.iter().filter(|(_, s)| s.is_some()).count();
        Some(Self {
            score: Score {
                hand_digs,
                loot,
                hazards,
            },
            steps: path.len() - 1,
            obstacles,
            supplies,
            path,
            objectives: objectives.to_vec(),
            taken: winner.taken.clone(),
        })
    }
}

fn shortest_route(problem: &Problem, all: &[Baseline], winners: &Winners) -> Option<Route> {
    let score = winners.best?;
    let mut jobs = BTreeMap::new();
    for config in &winners.configs {
        let tree = problem.bfs(problem.start, &config.allowed);
        let rooms: Vec<_> = problem
            .rooms
            .iter()
            .copied()
            .filter(|&i| tree.reaches(i))
            .collect();
        combinations(
            &rooms,
            problem.required_new,
            &mut problem.mandatory.clone(),
            &mut |objectives| {
                let trip = Trip::new(problem, &config.allowed, objectives, &config.taken, []);
                let key = (objectives.to_vec(), &config.taken, trip.distances());
                jobs.entry(key).or_insert_with(Vec::new).push(config);
            },
        );
    }

    let mut best = None;
    for ((objectives, _, distances), configs) in jobs {
        // Only one permutation search per identical matrix. A walk using
        // fewer obstacles is also represented under its exact obstacle set.
        let config = configs.iter().min_by_key(|c| c.obstacles).unwrap();
        let trip = Trip::new(problem, &config.allowed, &objectives, &config.taken, []);
        let order = best_order(&distances, trip.stops.len());
        let route = Route::evaluate(
            problem,
            all,
            config,
            score.loot,
            &objectives,
            trip.path(&order),
        )
        .or_else(|| {
            // A shortest walk can omit a hazard and thereby change which
            // minimum baselines qualify. In that case the original matrix
            // no longer describes the constraint. Realize each H exactly
            // by adding its hazards and enumerating the enlarged orders.
            configs
                .into_iter()
                .filter_map(|config| {
                    let hazards = problem
                        .hazards
                        .iter()
                        .copied()
                        .filter(|&i| config.allowed[i]);
                    let exact = Trip::new(
                        problem,
                        &config.allowed,
                        &objectives,
                        &config.taken,
                        hazards,
                    );
                    let order = best_order(&exact.distances(), exact.stops.len());
                    Route::evaluate(
                        problem,
                        all,
                        config,
                        score.loot,
                        &objectives,
                        exact.path(&order),
                    )
                })
                .min()
        });
        if let Some(route) = route
            && best.as_ref().is_none_or(|previous| &route < previous)
        {
            best = Some(route);
        }
    }
    best
}

pub(super) fn plan_bounty_raid(
    map: &MapTopology,
    quest: &QuestGoal,
    position: &PartyPosition,
    party: &PartyState,
) -> Option<RoutePlan> {
    let start = resolve_start(map, position)?;
    let problem = Problem::new(map, quest, start);
    let all = baselines(&problem);
    all.first()?;
    let loot = CurioLoot::new(map, quest, party);
    let inventory = Inventory::new(&problem, party, &loot);
    let winners = allocations(&problem, &all, inventory);
    let route = shortest_route(&problem, &all, &winners)?;
    Some(build_route_plan(
        map,
        &route.path,
        &route.objectives,
        &route.taken,
    ))
}

#[cfg(test)]
mod tests {
    use super::plan_bounty_raid;
    use crate::game::model::{Knowledge, TileContent::*};
    use crate::game::routing::{
        RoutePlan,
        test_support::{Raid, loot, objective, path, tile},
    };

    impl Raid {
        fn solve(&self) -> Option<RoutePlan> {
            self.run(plan_bounty_raid)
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
        raid.map.nodes[1].content = Battle;
        assert_eq!(path(&raid.plan()), [0]);
        assert!(raid.plan().actions.is_empty());
    }

    #[test]
    fn only_unrevealed_traps_cost_a_hazard() {
        let mut raid = Raid::line(&[Empty, Trap, Curio]);
        raid.curio(2, "crate");
        for knowledge in [Knowledge::Unexplored, Knowledge::Hidden] {
            raid.map.nodes[1].knowledge = knowledge;
            assert_eq!(path(&raid.plan()), [0]);
        }
        for knowledge in [Knowledge::Scouted, Knowledge::Visited] {
            raid.map.nodes[1].knowledge = knowledge;
            assert_eq!(path(&raid.plan()), [0, 1, 2]);
        }
    }

    #[test]
    fn one_extra_battle_needs_one_room_or_two_corridor_interactions() {
        let mut raid = Raid::line(&[Empty, Battle, Curio, Curio]);
        raid.curio(2, "crate");
        assert_eq!(path(&raid.plan()), [0]);
        raid.map.nodes[2].is_room = true;
        assert_eq!(raid.plan().actions, [loot(2, None)]);
        raid.map.nodes[2].is_room = false;
        raid.curio(3, "sack");
        assert_eq!(raid.plan().actions, [loot(2, None), loot(3, None)]);
        raid.map.nodes[2].curio_id = None;
        raid.map.nodes[3].is_room = true;
        raid.map.nodes[3].is_secret = true;
        raid.map.nodes[3].content = SecretTreasure;
        raid.map.nodes[3].curio_id = None;
        assert_eq!(raid.plan().actions, [loot(3, None)]);
    }

    #[test]
    fn extra_hazards_share_the_threshold_across_branches() {
        let mut raid = Raid::new(
            &[Empty, Battle, Curio, Curio, Battle, Curio],
            &[(0, 1), (1, 2), (2, 3), (0, 4), (4, 5)],
        );
        for i in [2, 3] {
            raid.map.nodes[i].is_room = true;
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
        raid.map.nodes[1].content = Empty;
        let free = raid.plan();
        assert_eq!(free.actions, [loot(2, None), loot(3, None)]);
        assert!(!free.path.contains(&tile(4)));
    }

    #[test]
    fn unavailable_supplies_leave_a_locked_room_below_threshold() {
        let mut raid = Raid::line(&[Empty, Battle, Curio]);
        raid.map.nodes[2].is_room = true;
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
        raid.map.nodes[2].is_room = true;
        let plan = raid.plan();
        assert_eq!(path(&plan), [0, 2, 3, 4]);
        assert_eq!(plan.actions, [loot(2, None), objective(4)]);
    }

    #[test]
    fn actual_walk_must_visit_the_baseline_that_justifies_extra_hazards() {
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
            raid.map.nodes[i].is_room = i != 7;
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
            raid.map.nodes[3].content = Obstacle;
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
        raid.map.nodes[3].content = Obstacle;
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
            raid.map.nodes[1].content = content;
            let plan = raid.plan();
            assert_eq!(path(&plan), [0, 1, 2, 1, 3, 4, 5]);
            assert_eq!(plan.actions, [objective(2), objective(5)]);
        }
    }

    #[test]
    fn quest_supplies_are_reserved_before_optional_loot_and_obstacles() {
        let mut raid = Raid::line(&[Empty, Curio, Curio, QuestRoom, Curio]);
        raid.quest.quest_type = "activate".into();
        raid.curio(1, "cc_hive");
        raid.curio(2, "cc_hive_quest");
        raid.map.nodes[2].curio_is_quest = true;
        raid.map.nodes[2].curio_quest_supply = Some("torch".into());
        raid.map.nodes[3].curio_quest_supply = Some("shovel".into());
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
        detour.map.nodes[4].curio_quest_supply = Some("shovel".into());
        detour.supply("shovel", 1);
        assert_eq!(path(&detour.plan()), [0, 2, 3, 4]);
        detour.supply("shovel", 2);
        assert_eq!(path(&detour.plan()), [0, 1, 4]);
    }

    #[test]
    fn revisiting_the_start_never_charges_a_hazard_or_an_obstacle() {
        use super::Problem;

        for start in [Battle, Trap, Obstacle] {
            let raid = Raid::new(&[start, QuestRoom, QuestRoom], &[(0, 1), (0, 2)]);
            let problem = Problem::new(&raid.map, &raid.quest, 0);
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
        raid.quest.quest_type = "cleanse".into();
        for i in [0, 2, 3, 4] {
            raid.map.nodes[i].is_room = true;
        }
        raid.map.nodes[2].is_secret = true;
        raid.curio(3, "crate");
        assert_eq!(
            raid.plan().actions,
            [objective(0), objective(3), loot(3, None)]
        );
    }

    #[test]
    fn kill_and_plot_goals_accept_flags_and_matching_encounters_only_in_battles() {
        let mut raid = Raid::line(&[Empty, QuestRoom, Battle, Empty, Battle, BossBattle]);
        raid.quest.goal_ids = vec!["kill_drowned_crew".into()];
        for i in [3, 4] {
            raid.map.nodes[i].encounter_monster_ids = vec!["drowned_captain_B".into()];
        }
        for kind in ["kill_boss", "plot_quest"] {
            raid.quest.quest_type = kind.into();
            assert_eq!(raid.plan().actions, [objective(4), objective(5)]);
        }
        raid.map.nodes[5].is_boss = false;
        assert_eq!(raid.plan().actions, [objective(4)]);
        raid.quest.goal_ids.clear();
        assert_eq!(raid.plan().actions, [objective(1)]);
    }

    #[test]
    fn exploration_counts_start_and_visited_rooms_and_picks_the_nearest_subset() {
        // Ten ordinary rooms. Start plus six visited leave two to choose.
        let mut raid = Raid::line(&[EmptyRoom; 11]);
        for (i, node) in raid.map.nodes.iter_mut().enumerate() {
            node.is_room = true;
            node.is_secret = i == 1;
            if (2..=7).contains(&i) {
                node.knowledge = Knowledge::Visited;
            }
        }
        raid.map.nodes[8].content = Curio;
        raid.curio(8, "crate");
        for kind in ["explore", "unknown"] {
            raid.quest.quest_type = kind.into();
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
        raid.position.current = None;
        assert!(raid.solve().is_none());
        raid.position.current = Some(tile(99));
        assert!(raid.solve().is_none());

        let mut disconnected = Raid::new(&[Empty, QuestRoom], &[]);
        assert!(disconnected.solve().is_none());
        disconnected.quest.quest_type = "explore".into();
        for node in &mut disconnected.map.nodes {
            node.is_room = true;
        }
        assert!(disconnected.solve().is_none());
    }

    mod oracle {
        use crate::game::routing::{PlanMode, test_support::check_walk_oracle};

        #[test]
        fn matches_every_metric_of_exhaustive_walks_and_interactions() {
            assert_eq!(check_walk_oracle(PlanMode::BountyRaid, &[&[2]]), 96);
        }
    }
}
