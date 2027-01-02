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
    use crate::expedition::TileContent::*;
    use crate::expedition::plan::{PlanMode, RoutePlan, tests::*};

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
    fn matches_the_walk_oracle_across_room_layouts() {
        let layouts: &[&[usize]] = &[&[0, 2, 5], &[1, 3, 4], &[0, 1, 2, 4, 5]];
        assert_eq!(check_walk_oracle(PlanMode::Fastest, layouts), 288);
    }
}
