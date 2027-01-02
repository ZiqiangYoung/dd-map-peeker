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

fn allocations(problem: &Problem) -> Vec<Allocation> {
    let all = &problem.min_hazard_sets;
    let inventory = &problem.inventory;
    let mut stock = inventory.amounts.clone();
    let mut picks = Vec::with_capacity(inventory.curios.len());
    let mut best = MinSet::default();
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
        let config = configs.iter().min_by_key(|c| c.obstacles).unwrap();
        let trip = Trip::new(problem, &config.allowed, &objectives, picks, []);
        let order = best_order(&distances, trip.stops.len());
        let walk = checked_walk(problem, config, trip.path(&order)).or_else(|| {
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
    use crate::expedition::plan::{PlanMode, tests::check_walk_oracle};

    #[test]
    fn matches_every_metric_of_exhaustive_walks_and_interactions() {
        assert_eq!(check_walk_oracle(PlanMode::Bounty, &[&[2]]), 96);
    }
}
