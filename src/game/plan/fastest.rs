//! Minimize hand digging, then room entries, then maximize loot within the
//! minimum threat sets. Entering a room again costs another visit.

use std::cmp::Reverse;
use std::collections::{BTreeMap, BinaryHeap};
use std::ops::Add;

use super::RoutePlan;
use super::loot::LootValue;
use super::problem::{CurioPick, Problem};
use super::search::{Allocation, Distance, Tree, solve_tours, subsets, visit_assignments};

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Ord, PartialOrd)]
struct Leg {
    room_visits: usize,
    steps: usize,
}

impl Distance for Leg {
    type RoomCost = usize;

    fn room_cost(problem: &Problem, path: &[usize]) -> usize {
        path[1..]
            .iter()
            .filter(|&&i| problem.nodes[i].is_room)
            .count()
    }

    const MAX: Self = Self {
        room_visits: usize::MAX,
        steps: usize::MAX,
    };
}

impl Add for Leg {
    type Output = Self;

    #[inline(always)]
    fn add(self, other: Self) -> Self {
        Self {
            room_visits: self.room_visits + other.room_visits,
            steps: self.steps + other.steps,
        }
    }
}

// Equal-cost predecessors have equal depth. Compare the first different
// node after their common prefix, even if the graph's adjacency is unsorted.
fn earlier_prefix(mut a: usize, mut b: usize, parent: &[usize]) -> bool {
    let mut earlier = false;
    while a != b {
        earlier = a < b;
        a = parent[a];
        b = parent[b];
    }
    earlier
}

fn dijkstra(problem: &Problem, source: usize, allowed: &[bool]) -> Tree<Leg> {
    let mut distance = vec![Leg::MAX; problem.nodes.len()];
    let mut parent = vec![usize::MAX; problem.nodes.len()];
    distance[source] = Leg::default();
    let mut queue = BinaryHeap::from([Reverse((distance[source], source))]);
    while let Some(Reverse((cost, u))) = queue.pop() {
        if cost != distance[u] {
            continue;
        }
        for &v in &problem.adj[u] {
            if !allowed[v] {
                continue;
            }
            // Charge the destination only, so joining legs counts each
            // arrival once and never charges the initial position.
            let next = cost
                + Leg {
                    room_visits: usize::from(problem.nodes[v].is_room),
                    steps: 1,
                };
            if next < distance[v] {
                distance[v] = next;
                parent[v] = u;
                queue.push(Reverse((next, v)));
            } else if next == distance[v] && earlier_prefix(u, parent[v], &parent) {
                // All predecessors have strictly smaller costs than v.
                parent[v] = u;
            }
        }
    }
    Tree { distance, parent }
}

struct Assignment {
    value: LootValue,
    supplies: usize,
    picks: Vec<CurioPick>,
    shovels_left: usize,
}

pub(super) fn solve(problem: &Problem) -> RoutePlan {
    let inventory = &problem.inventory;
    let mut stock = inventory.amounts.clone();
    let mut picks = Vec::with_capacity(inventory.curios.len());
    let mut min_digs = usize::MAX;
    let mut candidates = Vec::new();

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
                // Within this mask a fixed set of looted nodes has the same
                // possible walks for every supply assignment. The enumeration
                // visits curios in node order, so the key is already canonical.
                let mut groups: BTreeMap<Vec<usize>, Assignment> = BTreeMap::new();
                let mut nodes = Vec::with_capacity(inventory.curios.len());
                visit_assignments(
                    inventory,
                    &tree,
                    &mut stock,
                    &mut picks,
                    |shovels_left, picks, value| {
                        let digs = obstacles.saturating_sub(shovels_left);
                        if digs < min_digs {
                            min_digs = digs;
                            groups.clear();
                            candidates.clear();
                        }
                        if digs != min_digs {
                            return;
                        }
                        nodes.clear();
                        nodes.extend(picks.iter().map(|p| p.node));
                        let supplies = picks.iter().filter(|p| p.supply.is_some()).count();
                        if groups.get(&nodes).is_none_or(|old| {
                            (Reverse(value), supplies, picks)
                                < (Reverse(old.value), old.supplies, old.picks.as_slice())
                        }) {
                            groups.insert(
                                nodes.clone(),
                                Assignment {
                                    value,
                                    supplies,
                                    picks: picks.to_vec(),
                                    shovels_left,
                                },
                            );
                        }
                    },
                );
                candidates.extend(groups.into_values().map(|choice| Allocation {
                    allowed: mask.to_vec(),
                    obstacles,
                    shovels_left: choice.shovels_left,
                    picks: choice.picks,
                    loot: choice.value,
                }));
            },
        );
    }
    solve_tours(problem, &candidates, |i, mask| dijkstra(problem, i, mask))
}

#[cfg(test)]
mod tests {
    use crate::game::model::TileContent::*;
    use crate::game::plan::{PlanMode, RoutePlan, tests::*};

    fn plan(raid: &Raid) -> RoutePlan {
        raid.run(PlanMode::Fastest).expect("feasible fast raid")
    }

    #[test]
    fn skips_optional_ordinary_and_secret_loot_rooms() {
        let mut raid = Raid::new(
            &[EmptyRoom, QuestRoom, Curio, SecretTreasure],
            &[(0, 1), (0, 2), (1, 3)],
        );
        for node in &mut raid.nodes {
            node.is_room = true;
        }
        raid.nodes[3].is_secret = true;
        raid.curio(2, "heirloom_chest");
        raid.curio(3, "secret_stash");
        raid.supply("skeleton_key", 2);
        let result = plan(&raid);
        assert_eq!(path(&result), [0, 1]);
        assert_eq!(result.actions, [objective(1)]);
    }

    #[test]
    fn skips_a_corridor_crate_that_requires_reentering_the_start_room() {
        let mut raid = Raid::line(&[Curio, EmptyRoom, Empty, QuestRoom]);
        raid.start = Some(1);
        raid.nodes[1].is_room = true;
        raid.nodes[3].is_room = true;
        raid.curio(0, "crate");

        // Taking the crate would charge a return to room 1 before room 3.
        let result = plan(&raid);
        assert_eq!(path(&result), [1, 2, 3]);
        assert_eq!(result.actions, [objective(3)]);
    }

    #[test]
    fn takes_a_corridor_crate_after_leaving_the_final_quest_room() {
        let mut raid = Raid::line(&[EmptyRoom, Empty, QuestRoom, Curio]);
        raid.nodes[0].is_room = true;
        raid.nodes[2].is_room = true;
        raid.curio(3, "crate");

        // The walk can end at the crate without returning to room 2.
        let result = plan(&raid);
        assert_eq!(path(&result), [0, 1, 2, 3]);
        assert_eq!(result.actions, [objective(2), loot(3, None)]);
    }

    #[test]
    fn corridor_start_visits_the_farther_objective_first_to_avoid_room_reentry() {
        let mut raid = Raid::new(
            &[Empty, EmptyRoom, Curio, Empty, Empty, QuestRoom],
            &[(0, 1), (1, 2), (0, 3), (3, 4), (4, 5)],
        );
        raid.nodes[1].is_room = true;
        raid.nodes[2].curio_is_quest = true;
        raid.nodes[5].is_room = true;

        // Both orders visit the same rooms. Starting with the far room
        // takes eight steps and two entries, versus seven steps and three.
        let result = plan(&raid);
        assert_eq!(path(&result), [0, 3, 4, 5, 4, 3, 0, 1, 2]);
        assert_eq!(result.actions, [objective(5), objective(2)]);

        // With corridor 1, both orders enter only room 5. Steps decide.
        raid.nodes[1].is_room = false;
        raid.nodes[1].content = Empty;
        let result = plan(&raid);
        assert_eq!(path(&result), [0, 1, 2, 1, 0, 3, 4, 5]);
        assert_eq!(result.actions, [objective(2), objective(5)]);
    }

    #[test]
    fn rejects_loot_that_requires_reentering_the_junction_room() {
        let mut raid = Raid::new(
            &[EmptyRoom, Curio, QuestRoom, Empty, Curio],
            &[(0, 1), (1, 2), (1, 3), (3, 4)],
        );
        for i in [0, 1, 2] {
            raid.nodes[i].is_room = true;
        }
        raid.curio(1, "sack");
        raid.curio(4, "crate");
        let result = plan(&raid);
        assert_eq!(path(&result), [0, 1, 2]);
        assert_eq!(result.actions, [loot(1, None), objective(2)]);

        // Returning through a corridor costs no room visit. The shortest
        // way to get both curios ends on the longer branch.
        raid.nodes[1].is_room = false;
        let result = plan(&raid);
        assert_eq!(path(&result), [0, 1, 2, 1, 3, 4]);
        assert_eq!(result.actions, [loot(1, None), objective(2), loot(4, None)]);
    }

    #[test]
    fn three_stop_orders_charge_room_arrivals_in_each_direction() {
        let mut raid = Raid::new(
            &[EmptyRoom, QuestRoom, QuestRoom, QuestRoom],
            &[(0, 3), (0, 2), (0, 1)],
        );
        raid.nodes[0].is_room = true;
        raid.nodes[1].is_room = true;
        let problem = raid.problem().unwrap();
        let from = |i| super::dijkstra(&problem, i, &[true; 4]);
        assert_eq!(from(1).distance[2].room_visits, 1);
        assert_eq!(from(2).distance[1].room_visits, 2);

        // All six orders enter the start twice and node 1 once. Reusing
        // the forward cost for a reverse leg would break this tie.
        assert_eq!(path(&plan(&raid)), [0, 1, 0, 2, 0, 3]);
    }

    #[test]
    fn equal_room_routes_choose_heirlooms_across_room_and_hazard_sets() {
        // With plain curios both routes share the empty hazard set. With
        // battles each route is its own one-hazard minimum set.
        for content in [Curio, BattleAndCurio] {
            let mut raid = Raid::new(
                &[EmptyRoom, content, content, QuestRoom, Empty],
                &[(0, 1), (1, 3), (0, 2), (2, 4), (4, 3)],
            );
            for i in 0..=3 {
                raid.nodes[i].is_room = true;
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
            raid.nodes[i].is_room = true;
        }
        raid.curio(1, "heirloom_chest");
        raid.supply("skeleton_key", 1);
        assert_eq!(path(&plan(&raid)), [0, 2, 3, 4]);
    }

    #[test]
    fn fewer_entries_cannot_justify_extra_hazards_or_hand_digs() {
        let mut raid = Raid::new(
            &[EmptyRoom, Battle, EmptyRoom, EmptyRoom, QuestRoom],
            &[(0, 1), (1, 4), (0, 2), (2, 3), (3, 4)],
        );
        for node in &mut raid.nodes {
            node.is_room = true;
        }
        for content in [Battle, Trap, Obstacle] {
            raid.nodes[1].content = content;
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
            raid.nodes[i].is_room = true;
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
        raid.nodes[0].is_room = true;
        raid.nodes[2].is_room = true;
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
        check_gather_and_activate(PlanMode::Fastest);
    }

    #[test]
    fn cleanse_and_kill_match_different_battles() {
        check_cleanse_and_kill(PlanMode::Fastest);
    }

    #[test]
    fn explore_counts_visited_rooms_and_rounds_up() {
        check_exploration(PlanMode::Fastest);
    }

    #[test]
    fn missing_start_or_unreachable_goal_has_no_plan() {
        check_invalid_inputs(PlanMode::Fastest);
    }

    #[test]
    fn matches_the_walk_oracle_across_room_layouts() {
        let layouts: &[&[usize]] = &[&[0, 2, 5], &[1, 3, 4], &[0, 1, 2, 4, 5]];
        assert_eq!(check_walk_oracle(PlanMode::Fastest, layouts), 288);
    }
}
