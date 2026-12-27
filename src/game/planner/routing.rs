use super::DungeonGraph;
use crate::game::graph::ShortestPathTree;
use std::collections::HashMap;
use std::rc::Rc;

type Mask = u128;

// Point 0 is the start. Bit i corresponds to point i + 1, so that a
// subset value table needs no extra dimension for the standing tile.
fn bit(point: usize) -> Mask {
    if point == 0 { 0 } else { 1 << (point - 1) }
}

pub(super) struct PairwisePaths {
    pub points: Vec<usize>,
    trees: Vec<Rc<ShortestPathTree>>,
    pub pair_dist: Vec<Vec<i64>>,
    pub cover_mask: Vec<Vec<Mask>>,
}

impl PairwisePaths {
    pub fn unweighted(graph: &DungeonGraph, points: Vec<usize>, blocked: &[bool]) -> Self {
        let trees = points
            .iter()
            .map(|&n| Rc::new(graph.bfs_allowed(n, blocked)))
            .collect();
        Self::from_trees(points, trees)
    }

    pub fn weighted(
        graph: &DungeonGraph,
        points: Vec<usize>,
        enter_cost: impl Fn(usize) -> Option<i64>,
    ) -> Self {
        let trees = points
            .iter()
            .map(|&n| Rc::new(graph.dijkstra(n, &enter_cost)))
            .collect();
        Self::from_trees(points, trees)
    }

    /// A final boss is a destination only. Attach its cheapest incoming
    /// edge after the search so that no leg uses the boss as a shortcut.
    pub fn weighted_to_terminal(
        graph: &DungeonGraph,
        points: Vec<usize>,
        enter_cost: impl Fn(usize) -> Option<i64>,
        terminal: usize,
    ) -> Self {
        let trees = points
            .iter()
            .map(|&n| {
                let mut tree = graph.dijkstra(n, |v| {
                    if v == terminal || n == terminal {
                        None
                    } else {
                        enter_cost(v)
                    }
                });
                if terminal != n
                    && let Some(cost) = enter_cost(terminal)
                    && let Some(&prev) = graph.adj[terminal].iter().min_by_key(|&&u| tree.dist[u])
                    && tree.dist[prev] != i64::MAX
                {
                    tree.dist[terminal] = tree.dist[prev].saturating_add(cost);
                    tree.prev[terminal] = Some(prev);
                }
                Rc::new(tree)
            })
            .collect();
        Self::from_trees(points, trees)
    }

    fn from_trees(points: Vec<usize>, trees: Vec<Rc<ShortestPathTree>>) -> Self {
        assert!(points.len() <= Mask::BITS as usize + 1);
        let mut bits = HashMap::new();
        for (i, &node) in points.iter().enumerate() {
            *bits.entry(node).or_insert(0) |= bit(i);
        }
        let mut pair_dist = Vec::new();
        let mut cover_mask = Vec::new();
        for tree in &trees {
            pair_dist.push(points.iter().map(|&n| tree.dist[n]).collect());
            cover_mask.push(
                points
                    .iter()
                    .map(|&n| {
                        tree.reconstruct_path(n).map_or(0, |path| {
                            path.iter()
                                .fold(0, |mask, v| mask | bits.get(v).copied().unwrap_or(0))
                        })
                    })
                    .collect(),
            );
        }
        Self {
            points,
            trees,
            pair_dist,
            cover_mask,
        }
    }

    /// Indices include the new start. Recompute coverage in the new bit order.
    pub fn submatrix(&self, subset: &[usize]) -> Self {
        Self::from_trees(
            subset.iter().map(|&i| self.points[i]).collect(),
            subset.iter().map(|&i| self.trees[i].clone()).collect(),
        )
    }

    pub fn stitch(&self, order: &[usize]) -> Option<Vec<usize>> {
        let mut path = vec![*self.points.get(*order.first()?)?];
        for pair in order.windows(2) {
            let leg = self
                .trees
                .get(pair[0])?
                .reconstruct_path(*self.points.get(pair[1])?)?;
            path.extend(leg.into_iter().skip(1));
        }
        Some(path)
    }

    fn coverage(&self, order: &[usize]) -> Mask {
        order.windows(2).fold(self.cover_mask[0][0], |mask, w| {
            mask | self.cover_mask[w[0]][w[1]]
        })
    }

    /// A required stop on a shortest leg can be made explicit at zero cost.
    fn materialize(&self, order: &[usize], required: Mask) -> Option<Vec<usize>> {
        let mut result = vec![0];
        let mut seen = 0;
        for w in order.windows(2) {
            for node in self.trees[w[0]].reconstruct_path(self.points[w[1]])? {
                for (i, &n) in self.points.iter().enumerate().skip(1) {
                    if n == node && required & !seen & bit(i) != 0 && i != w[1] {
                        result.push(i);
                        seen |= bit(i);
                    }
                }
            }
            result.push(w[1]);
            seen |= bit(w[1]);
        }
        Some(result)
    }
}

pub(super) struct VisitOrderSolver<'a> {
    pub paths: &'a PairwisePaths,
    pub must_mask: Mask,
    pub choice_mask: Mask,
    pub choice_count: usize,
    pub allowed_end_mask: Option<Mask>,
    pub subset_value: Option<&'a [i64]>,
    pub top_k: usize,
}

#[derive(Clone, Copy, Ord, PartialOrd, PartialEq, Eq)]
struct Label {
    cost: i64,
    parent: Option<(Mask, usize, usize)>,
}

fn keep_best<T: Ord>(list: &mut Vec<T>, value: T, k: usize) {
    let idx = list.partition_point(|v| v < &value);
    if idx < k && list.get(idx) != Some(&value) {
        list.insert(idx, value);
        list.truncate(k);
    }
}

impl VisitOrderSolver<'_> {
    fn covered(&self, mask: Mask) -> bool {
        (mask & self.must_mask) == self.must_mask
            && (mask & self.choice_mask).count_ones() as usize >= self.choice_count
    }

    fn valid(&self, order: &[usize]) -> bool {
        let Some(&last) = order.last() else {
            return false;
        };
        self.covered(self.paths.coverage(order))
            && self.allowed_end_mask.is_none_or(|m| m & bit(last) != 0)
    }

    /// Held-Karp over actual coverage, including incidental visits. A state
    /// retains k prefixes because all share exactly the same continuations.
    pub fn exact(&self) -> Vec<Vec<usize>> {
        let p = self.paths;
        let n = p.points.len();
        if n == 0 || self.top_k == 0 {
            return vec![];
        }
        let count = 1usize
            .checked_shl((n - 1) as u32)
            .expect("use heuristic for large target sets");
        let mut dp = HashMap::new();
        dp.insert(
            (p.cover_mask[0][0], 0),
            vec![Label {
                cost: 0,
                parent: None,
            }],
        );
        let mut finals = Vec::new();
        for raw in 0..count {
            let mask = raw as Mask;
            for last in 0..n {
                let Some(labels) = dp.get(&(mask, last)).cloned() else {
                    continue;
                };
                for (idx, label) in labels.into_iter().enumerate() {
                    let key = (mask, last, idx);
                    if self.covered(mask)
                        && self.allowed_end_mask.is_none_or(|m| m & bit(last) != 0)
                    {
                        let value = self.subset_value.map_or(0, |v| v[raw]);
                        keep_best(
                            &mut finals,
                            (label.cost.saturating_sub(value), label.cost, key, None),
                            self.top_k,
                        );
                    }
                    for next in 1..n {
                        let d = p.pair_dist[last][next];
                        if next == last || d == i64::MAX {
                            continue;
                        }
                        let Some(cost) = label.cost.checked_add(d) else {
                            continue;
                        };
                        let hit = mask | p.cover_mask[last][next];
                        if hit == mask {
                            // An end may already have been crossed on the way out.
                            if self.covered(mask)
                                && self.allowed_end_mask.is_some_and(|m| m & bit(next) != 0)
                            {
                                let value = self.subset_value.map_or(0, |v| v[raw]);
                                keep_best(
                                    &mut finals,
                                    (cost.saturating_sub(value), cost, key, Some(next)),
                                    self.top_k,
                                );
                            }
                            continue;
                        }
                        keep_best(
                            dp.entry((hit, next)).or_default(),
                            Label {
                                cost,
                                parent: Some(key),
                            },
                            self.top_k,
                        );
                    }
                }
            }
        }
        finals
            .into_iter()
            .map(|(_, _, key, end)| {
                let mut order: Vec<usize> = end.into_iter().collect();
                let mut cursor = Some(key);
                while let Some((mask, last, idx)) = cursor {
                    order.push(last);
                    cursor = dp[&(mask, last)][idx].parent;
                }
                order.reverse();
                order
            })
            .collect()
    }

    /// Build a nearest-neighbor skeleton for each allowed finish, then
    /// explicitly retain incidental required stops before changing any legs.
    pub fn heuristic(
        &self,
        value: &mut impl FnMut(Mask) -> i64,
        max_deviation: Option<i64>,
    ) -> Vec<Vec<usize>> {
        let p = self.paths;
        if p.points.is_empty() {
            return vec![];
        }
        let ends: Vec<_> = match self.allowed_end_mask {
            None => vec![None],
            Some(m) => (1..p.points.len())
                .filter(|&i| m & bit(i) != 0)
                .map(Some)
                .collect(),
        };
        let mut best = Vec::new();
        for end in ends {
            let mut order = vec![0];
            let mut mask = p.cover_mask[0][0];
            loop {
                let last = *order.last().unwrap();
                let finish = end.map_or(0, |e| p.cover_mask[last][e]);
                let combined = mask | finish;
                if self.covered(combined) {
                    break;
                }
                let missing_must = self.must_mask & !combined;
                let candidates = if missing_must != 0 {
                    missing_must
                } else {
                    self.choice_mask & !combined
                };
                let next = (1..p.points.len())
                    .filter(|&i| {
                        Some(i) != end
                            && candidates & bit(i) != 0
                            && p.pair_dist[last][i] != i64::MAX
                    })
                    .min_by_key(|&i| p.pair_dist[last][i]);
                let Some(next) = next else {
                    break;
                };
                order.push(next);
                mask |= p.cover_mask[last][next];
            }
            order.extend(end);
            if !self.valid(&order) {
                continue;
            }
            let Some(mut order) = p.materialize(&order, self.must_mask | self.choice_mask) else {
                continue;
            };
            if end.is_some() {
                order.pop();
            }
            // Every covered required point is now explicit. A permutation
            // of the interior cannot change that set or the fixed endpoints.
            self.two_opt_improve(&mut order, &p.pair_dist, end);
            order.extend(end);
            self.insert_profit_stops(&mut order, value, max_deviation);
            if !self.valid(&order) {
                continue;
            }
            let reward = value(p.coverage(&order));
            keep_best(
                &mut best,
                (
                    travel(&order, &p.pair_dist, None).saturating_sub(reward),
                    order,
                ),
                self.top_k,
            );
        }
        best.into_iter().map(|(_, order)| order).collect()
    }

    /// Measure insertion deviation against the original skeleton before adding stops.
    pub(super) fn insert_profit_stops(
        &self,
        order: &mut Vec<usize>,
        value: &mut impl FnMut(Mask) -> i64,
        limit: Option<i64>,
    ) {
        let p = self.paths;
        let positions = |len| 1..=len - usize::from(self.allowed_end_mask.is_some());
        let delta = |seq: &[usize], i: usize, n: usize| {
            let from = seq[i - 1];
            let d = p.pair_dist[from][n];
            if i == seq.len() {
                d
            } else {
                let to = seq[i];
                if d == i64::MAX || p.pair_dist[n][to] == i64::MAX {
                    i64::MAX
                } else {
                    d.saturating_add(p.pair_dist[n][to])
                        .saturating_sub(p.pair_dist[from][to])
                }
            }
        };
        let candidates: Vec<_> = (1..p.points.len())
            .filter(|&n| {
                value(bit(n)) > 0
                    && limit
                        .is_none_or(|cut| positions(order.len()).any(|i| delta(order, i, n) <= cut))
            })
            .collect();
        loop {
            let covered = p.coverage(order);
            let current = value(covered);
            let mut best = None;
            for &n in &candidates {
                if covered & bit(n) != 0 {
                    continue;
                }
                for i in positions(order.len()) {
                    let cost = delta(order, i, n);
                    if cost == i64::MAX {
                        continue;
                    }
                    let mut trial = order.clone();
                    trial.insert(i, n);
                    let hit = p.coverage(&trial);
                    if !self.valid(&trial) || covered & !hit != 0 {
                        continue;
                    }
                    // A newly covered chest may merely replace an existing
                    // use of the same key. Count only the net increase.
                    let gain = value(hit) - current - cost;
                    if gain > 0 && best.as_ref().is_none_or(|(old, _)| gain > *old) {
                        best = Some((gain, trial));
                    }
                }
            }
            let Some((_, trial)) = best else {
                break;
            };
            *order = trial;
        }
    }
}

fn travel(order: &[usize], dist: &[Vec<i64>], end: Option<usize>) -> i64 {
    let cost = order
        .windows(2)
        .fold(0i64, |s, w| s.saturating_add(dist[w[0]][w[1]]));
    cost.saturating_add(end.map_or(0, |e| dist[*order.last().unwrap()][e]))
}

impl VisitOrderSolver<'_> {
    /// The start and all mandatory points are explicit. Reverse only interior
    /// slices and evaluate directed costs, including the final connection.
    fn two_opt_improve(
        &self,
        order: &mut [usize],
        pair_dist: &[Vec<i64>],
        fixed_end: Option<usize>,
    ) {
        let mut cost = travel(order, pair_dist, fixed_end);
        loop {
            let mut changed = false;
            for i in 1..order.len() {
                for j in i + 1..order.len() {
                    order[i..=j].reverse();
                    let trial = travel(order, pair_dist, fixed_end);
                    if trial < cost && {
                        let mut hit = self.paths.coverage(order);
                        if let Some(end) = fixed_end {
                            hit |= self.paths.cover_mask[order[order.len() - 1]][end];
                        }
                        self.covered(hit)
                    } {
                        cost = trial;
                        changed = true;
                    } else {
                        order[i..=j].reverse();
                    }
                }
            }
            if !changed {
                break;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::demo::build_demo_expedition;

    #[test]
    fn fixed_end_two_opt_prices_the_last_link_in_both_directions() {
        // On a line the shorter open prefix 0 -> 1 -> 2 ends far from 3.
        let snap = build_demo_expedition();
        let g = DungeonGraph::from_map(&snap.map);
        let p = PairwisePaths::weighted(&g, vec![2, 3, 0, 4], |_| Some(1));
        let d = &p.pair_dist;
        let solver = VisitOrderSolver {
            paths: &p,
            must_mask: 3,
            choice_mask: 0,
            choice_count: 0,
            allowed_end_mask: None,
            subset_value: None,
            top_k: 1,
        };
        let mut order = [0, 1, 2];
        solver.two_opt_improve(&mut order, d, Some(3));
        assert_eq!(order, [0, 2, 1]);
        assert_eq!(travel(&order, d, Some(3)), 6);
        solver.two_opt_improve(&mut order, d, None);
        assert_eq!(order, [0, 1, 2]);
    }

    #[test]
    fn two_opt_rejects_a_shorter_reversal_that_loses_incidental_coverage() {
        let snap = build_demo_expedition();
        let mut g = DungeonGraph::from_map(&snap.map);
        // The old order crosses point 3 on the first leg only. Reversing
        // it reaches point 2 first but takes the bypass around point 3.
        for neighbors in &mut g.adj {
            neighbors.clear();
        }
        for (a, b) in [(0, 1), (1, 2), (2, 3), (3, 4), (4, 5), (5, 0)] {
            g.adj[a].push(b);
            g.adj[b].push(a);
        }
        let p = PairwisePaths::weighted(&g, vec![0, 3, 5, 1], |_| Some(1));
        let solver = VisitOrderSolver {
            paths: &p,
            must_mask: 7,
            choice_mask: 0,
            choice_count: 0,
            allowed_end_mask: None,
            subset_value: None,
            top_k: 1,
        };
        let mut order = [0, 1, 2];
        assert!(solver.valid(&order));
        assert!(!solver.valid(&[0, 2, 1]));
        solver.two_opt_improve(&mut order, &p.pair_dist, None);
        assert_eq!(order, [0, 1, 2]);
    }

    #[test]
    fn masks_remap_and_stitch_in_both_distance_modes() {
        let snap = build_demo_expedition();
        let g = DungeonGraph::from_map(&snap.map);
        let p = PairwisePaths::weighted(&g, vec![0, 1, 2, 4], |n| Some(if n == 2 { 2 } else { 1 }));
        assert_eq!(p.pair_dist[0][3], 5);
        assert_eq!(p.cover_mask[0][3], 7);
        let sub = p.submatrix(&[0, 3, 1]);
        assert_eq!(sub.cover_mask[0][1], 3);
        assert_eq!(sub.stitch(&[0, 1]).unwrap(), [0, 1, 2, 3, 4]);
        let mut blocked = vec![false; g.nodes.len()];
        blocked[2] = true;
        let p = PairwisePaths::unweighted(&g, vec![0, 1, 4], &blocked);
        assert!(p.stitch(&[0, 2]).is_none());
    }

    #[test]
    fn exact_and_greedy_cover_intermediate_required_points_and_finish_at_boss() {
        let snap = build_demo_expedition();
        let g = DungeonGraph::from_map(&snap.map);
        let p = PairwisePaths::unweighted(&g, vec![0, 2, 4, 1], &vec![false; g.nodes.len()]);
        let solver = VisitOrderSolver {
            paths: &p,
            must_mask: 7,
            choice_mask: 0,
            choice_count: 0,
            allowed_end_mask: Some(bit(2)),
            subset_value: None,
            top_k: 2,
        };
        let exact = solver.exact();
        assert_eq!(exact.len(), 2);
        for order in exact {
            assert_eq!(p.stitch(&order).unwrap(), [0, 1, 2, 3, 4]);
        }
        assert_eq!(solver.heuristic(&mut |_| 0, None), vec![vec![0, 3, 1, 2]]);
    }

    #[test]
    fn joint_value_and_skeleton_deviation_control_optional_detour() {
        let snap = build_demo_expedition();
        let g = DungeonGraph::from_map(&snap.map);
        let p = PairwisePaths::unweighted(&g, vec![0, 2, 4], &vec![false; g.nodes.len()]);
        let mut solver = VisitOrderSolver {
            paths: &p,
            must_mask: 1,
            choice_mask: 0,
            choice_count: 0,
            allowed_end_mask: Some(1),
            subset_value: None,
            top_k: 1,
        };
        assert_eq!(solver.exact(), vec![vec![0, 1]]);
        solver.subset_value = Some(&[0, 0, 10, 10]);
        assert_eq!(p.stitch(&solver.exact()[0]).unwrap(), [0, 1, 2, 3, 4, 3, 2]);
        let mut value = |mask: Mask| solver.subset_value.unwrap()[mask as usize];
        assert_eq!(solver.heuristic(&mut value, Some(3)), vec![vec![0, 1]]);
        assert_eq!(solver.heuristic(&mut value, Some(4)), vec![vec![0, 2, 1]]);
    }

    #[test]
    fn joint_must_and_choice_constraints_count_overlap_once_in_exact_and_heuristic() {
        let snap = build_demo_expedition();
        let mut g = DungeonGraph::from_map(&snap.map);
        for neighbors in &mut g.adj {
            neighbors.clear();
        }
        // Star from 0: point 1 (dist 2), point 2 (dist 1), point 3 (dist 3).
        for (a, b) in [(0, 1), (1, 2), (0, 3), (0, 4), (4, 5), (5, 6)] {
            g.adj[a].push(b);
            g.adj[b].push(a);
        }
        // points: 0 -> node 0, 1 -> node 2 (dist 2, must & choice), 2 -> node 3 (dist 1, choice),
        // 3 -> node 6 (dist 3, choice).
        let p = PairwisePaths::unweighted(&g, vec![0, 2, 3, 6], &vec![false; g.nodes.len()]);
        let one_choice = VisitOrderSolver {
            paths: &p,
            must_mask: bit(1),
            choice_mask: bit(1) | bit(2) | bit(3),
            choice_count: 1,
            allowed_end_mask: None,
            subset_value: None,
            top_k: 1,
        };
        assert!(one_choice.valid(&[0, 1]));
        assert!(!one_choice.valid(&[0, 2]));
        // Visiting point 1 alone satisfies both must_mask and choice_count = 1.
        assert_eq!(one_choice.exact(), vec![vec![0, 1]]);
        assert_eq!(one_choice.heuristic(&mut |_| 0, None), vec![vec![0, 1]]);

        let two_choices = VisitOrderSolver {
            choice_count: 2,
            ..one_choice
        };
        assert!(!two_choices.valid(&[0, 1]));
        assert!(!two_choices.valid(&[0, 2, 3]));
        assert!(two_choices.valid(&[0, 2, 1]));
        // Shortest tour covering point 1 (must) + 1 more choice visits point 2 and point 1, skipping point 3.
        assert_eq!(two_choices.exact(), vec![vec![0, 2, 1]]);
        assert_eq!(two_choices.heuristic(&mut |_| 0, None), vec![vec![0, 2, 1]]);
    }
}
