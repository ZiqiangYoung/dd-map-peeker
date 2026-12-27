//! Connectivity under distinct, one-time entry costs.
use super::{BranchQuota, DungeonGraph};
use std::collections::{HashSet, VecDeque};

pub(super) struct CondensationGraph {
    zone: Vec<Option<usize>>,
    members: Vec<Vec<usize>>,
    gate: Vec<Option<usize>>,
    adj: Vec<Vec<usize>>,
    root: usize,
}

impl CondensationGraph {
    /// Blocked nodes are absent. Each gate is a singleton, including gates
    /// directly adjacent to another gate. The standing tile is initially free.
    pub fn new(graph: &DungeonGraph, start: usize, gates: &[bool], blocked: &[bool]) -> Self {
        let mut zone = vec![None; graph.nodes.len()];
        let mut members = Vec::new();
        let mut gate = Vec::new();
        for n in 0..zone.len() {
            if zone[n].is_some() || (blocked[n] && n != start) {
                continue;
            }
            let id = members.len();
            zone[n] = Some(id);
            let controlled = gates[n] && n != start;
            gate.push(controlled.then_some(n));
            let mut group = vec![n];
            if !controlled {
                let mut cursor = 0;
                while cursor < group.len() {
                    for &v in &graph.adj[group[cursor]] {
                        if zone[v].is_none() && (v == start || (!gates[v] && !blocked[v])) {
                            zone[v] = Some(id);
                            group.push(v);
                        }
                    }
                    cursor += 1;
                }
            }
            members.push(group);
        }
        let mut adj = vec![Vec::new(); members.len()];
        for (i, group) in members.iter().enumerate() {
            for &u in group {
                adj[i].extend(
                    graph.adj[u]
                        .iter()
                        .filter_map(|&v| zone[v])
                        .filter(|&v| v != i),
                );
            }
            adj[i].sort_unstable();
            adj[i].dedup();
        }
        Self {
            root: zone[start].unwrap(),
            zone,
            members,
            gate,
            adj,
        }
    }

    /// Optimistic additional gates required to reach each zone separately.
    fn distances(&self, open: &[bool], closed: &[bool]) -> (Vec<usize>, Vec<usize>) {
        let mut dist = vec![usize::MAX; self.adj.len()];
        let mut prev = vec![self.root; self.adj.len()];
        let mut queue = VecDeque::from([self.root]);
        dist[self.root] = 0;
        while let Some(u) = queue.pop_front() {
            for &v in &self.adj[u] {
                if closed[v] {
                    continue;
                }
                let cost = usize::from(self.gate[v].is_some() && !open[v]);
                if dist[u] + cost < dist[v] {
                    dist[v] = dist[u] + cost;
                    prev[v] = u;
                    if cost == 0 {
                        queue.push_front(v);
                    } else {
                        queue.push_back(v);
                    }
                }
            }
        }
        (dist, prev)
    }
}

pub(super) struct MinSetSolver<'a> {
    graph: &'a CondensationGraph,
    must: Vec<usize>,
    choice: Vec<usize>,
    choice_count: usize,
    best: usize,
    solutions: Vec<Vec<usize>>,
    budget: usize,
}

impl<'a> MinSetSolver<'a> {
    pub fn solve(
        graph: &'a CondensationGraph,
        targets: &[usize],
        required: usize,
    ) -> Vec<Vec<usize>> {
        Self::solve_joint(graph, &[], targets, required)
    }

    pub fn solve_joint(
        graph: &'a CondensationGraph,
        must: &[usize],
        choice: &[usize],
        choice_count: usize,
    ) -> Vec<Vec<usize>> {
        if must.is_empty() && choice_count == 0 {
            return vec![vec![]];
        }
        let mut must_zones = Vec::new();
        for &n in must {
            let Some(z) = graph.zone[n] else {
                return vec![];
            };
            if !must_zones.contains(&z) {
                must_zones.push(z);
            }
        }
        let mut unique = HashSet::new();
        let choice_zones: Vec<_> = choice
            .iter()
            .filter(|&&n| unique.insert(n))
            .filter_map(|&n| graph.zone[n])
            .collect();
        if choice_zones.len() < choice_count {
            return vec![];
        }
        let size = graph.adj.len();
        let mut open = vec![false; size];
        let mut closed = vec![false; size];
        // Seed a feasible bound by repeatedly buying a nearest uncovered
        // target path. Even if the large-map budget expires we have a route.
        let mut seed = Vec::new();
        loop {
            let (dist, prev) = graph.distances(&open, &closed);
            if must_zones.iter().any(|&z| dist[z] == usize::MAX) {
                return vec![];
            }
            let mut z = if let Some(z) = must_zones
                .iter()
                .copied()
                .filter(|&z| dist[z] > 0)
                .min_by_key(|&z| dist[z])
            {
                z
            } else if choice_zones.iter().filter(|&&z| dist[z] == 0).count() < choice_count {
                let Some(z) = choice_zones
                    .iter()
                    .copied()
                    .filter(|&z| dist[z] > 0 && dist[z] != usize::MAX)
                    .min_by_key(|&z| dist[z])
                else {
                    return vec![];
                };
                z
            } else {
                break;
            };
            while dist[z] > 0 {
                if let Some(n) = graph.gate[z]
                    && !open[z]
                {
                    open[z] = true;
                    seed.push(n);
                }
                z = prev[z];
            }
        }
        seed.sort_unstable();
        let gates = graph.gate.iter().flatten().count();
        let mut solver = Self {
            graph,
            must: must_zones,
            choice: choice_zones,
            choice_count,
            best: seed.len(),
            solutions: vec![seed],
            budget: if gates > 24 {
                (4_000_000 / size).clamp(128, 50_000)
            } else {
                usize::MAX
            },
        };
        open.fill(false);
        solver.search(&mut open, &mut closed, &mut Vec::new());
        solver.solutions.sort_unstable();
        solver.solutions.dedup();
        solver.solutions
    }

    fn search(&mut self, open: &mut [bool], closed: &mut [bool], selected: &mut Vec<usize>) {
        if self.budget == 0 || selected.len() > self.best {
            return;
        }
        self.budget -= 1;
        let g = self.graph;
        let (dist, _) = g.distances(open, closed);
        let must_lower = self.must.iter().map(|&z| dist[z]).max().unwrap_or(0);
        let choice_lower = if self.choice_count == 0 {
            0
        } else {
            let mut costs: Vec<_> = self.choice.iter().map(|&z| dist[z]).collect();
            *costs.select_nth_unstable(self.choice_count - 1).1
        };
        let lower = must_lower.max(choice_lower);
        if lower > self.best - selected.len() {
            return;
        }
        if lower == 0 {
            if selected.len() < self.best {
                self.solutions.clear();
                self.best = selected.len();
            }
            let mut set = selected.clone();
            set.sort_unstable();
            self.solutions.push(set);
            return;
        }
        // Every feasible extension crosses the frontier. Exclude earlier
        // siblings to enumerate each connected set just once, in any ID order.
        let frontier: Vec<_> = (0..dist.len())
            .filter(|&z| {
                dist[z] == 1
                    && g.gate[z].is_some()
                    && !open[z]
                    && g.adj[z].iter().any(|&v| dist[v] == 0)
            })
            .collect();
        for &z in &frontier {
            if self.budget == 0 {
                break;
            }
            open[z] = true;
            selected.push(g.gate[z].unwrap());
            self.search(open, closed, selected);
            selected.pop();
            open[z] = false;
            closed[z] = true;
        }
        for z in frontier {
            closed[z] = false;
        }
    }
}

pub(super) struct BountyAccess {
    pub depth: Vec<usize>,
    condensed: CondensationGraph,
}

pub(super) struct BountyCandidate {
    pub gates: Vec<usize>,
    pub reachable: Vec<bool>,
    pub quotas: Vec<BranchQuota>,
}

impl BountyAccess {
    pub fn new(graph: &DungeonGraph, start: usize, optional: &[bool], blocked: &[bool]) -> Self {
        let depth = graph
            .zero_one_bfs::<1>((start, 0), |_, v| {
                (!blocked[v] || v == start).then_some((0, optional[v] && v != start))
            })
            .into_iter()
            .map(|[d]| d)
            .collect();
        Self {
            depth,
            condensed: CondensationGraph::new(graph, start, optional, blocked),
        }
    }

    /// `loot` is in material units (zero for unavailable interactions).
    /// On trees each cut gives a nested quota. In a cycle several cuts
    /// may each look dispensable, so branch before committing to an entrance.
    pub fn candidates(&self, loot: &[usize], limit: usize) -> Vec<BountyCandidate> {
        let g = &self.condensed;
        let mut gates: Vec<_> = g
            .gate
            .iter()
            .enumerate()
            .filter_map(|(z, n)| n.map(|n| (z, n)))
            .collect();
        gates.sort_by_key(|&(_, n)| std::cmp::Reverse(self.depth[n]));
        // Defer cutting a preferred entrance until other bypasses have
        // been considered. This also distinguishes three-way loops.
        let mut pending = VecDeque::from([(vec![false; g.adj.len()], None)]);
        let mut examined = HashSet::new();
        let mut seen = HashSet::new();
        let mut result = Vec::new();
        while let Some((mut closed, preferred)) = pending.pop_front() {
            if result.len() >= limit || examined.len() >= limit.saturating_mul(4) {
                break;
            }
            if !examined.insert((closed.clone(), preferred)) {
                continue;
            }
            loop {
                let reached = g.reachable(&closed);
                let mut quotas = Vec::new();
                let mut cuts = Vec::new();
                for &(z, _) in &gates {
                    if !reached[z] {
                        continue;
                    }
                    closed[z] = true;
                    let without = g.reachable(&closed);
                    closed[z] = false;
                    let mut nodes = Vec::new();
                    let mut required = 0;
                    for i in 0..reached.len() {
                        if reached[i] && !without[i] {
                            required += 2 * usize::from(g.gate[i].is_some());
                            nodes.extend(g.members[i].iter().copied());
                        }
                    }
                    if nodes.iter().map(|&n| loot[n]).sum::<usize>() < required {
                        // Two still reachable neighbors imply a bypass.
                        let cyclic = g.adj[z].iter().filter(|&&v| without[v]).count() >= 2;
                        if !cyclic && cuts.is_empty() {
                            cuts.push(z);
                            break;
                        }
                        if cyclic {
                            cuts.push(z);
                        }
                    } else {
                        quotas.push(BranchQuota { nodes, required });
                    }
                }
                if cuts.is_empty() {
                    let gates: Vec<_> = gates
                        .iter()
                        .filter(|(z, _)| reached[*z])
                        .map(|&(_, n)| n)
                        .collect();
                    if seen.insert(gates.clone()) {
                        let reachable = g
                            .zone
                            .iter()
                            .map(|z| z.is_some_and(|i| reached[i]))
                            .collect();
                        result.push(BountyCandidate {
                            gates,
                            reachable,
                            quotas,
                        });
                    }
                    break;
                }
                if cuts.len() > 1 && preferred == Some(cuts[0]) {
                    cuts.swap(0, 1);
                }
                for &z in cuts.iter().skip(1) {
                    if pending.len() + result.len() + 1 >= limit {
                        break;
                    }
                    let mut alternate = closed.clone();
                    alternate[z] = true;
                    pending.push_back((alternate, Some(cuts[0])));
                }
                closed[cuts[0]] = true;
            }
        }
        result
    }
}

impl CondensationGraph {
    fn reachable(&self, closed: &[bool]) -> Vec<bool> {
        let mut reached = vec![false; self.adj.len()];
        let mut queue = VecDeque::from([self.root]);
        reached[self.root] = true;
        while let Some(u) = queue.pop_front() {
            for &v in &self.adj[u] {
                if !closed[v] && !reached[v] {
                    reached[v] = true;
                    queue.push_back(v);
                }
            }
        }
        reached
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::demo::build_demo_expedition;

    fn topology(g: &mut DungeonGraph, edges: &[(usize, usize)], gates: &[usize]) -> Vec<bool> {
        for list in &mut g.adj {
            list.clear();
        }
        for &(a, b) in edges {
            g.adj[a].push(b);
            g.adj[b].push(a);
        }
        (0..g.nodes.len()).map(|i| gates.contains(&i)).collect()
    }

    #[test]
    fn shared_hub_beats_both_shortcuts_and_partial_coverage_keeps_every_tie() {
        let snap = build_demo_expedition();
        let mut g = DungeonGraph::from_map(&snap.map);
        let gates = topology(
            &mut g,
            &[
                (0, 1),
                (1, 4),
                (0, 2),
                (2, 5),
                (0, 6),
                (6, 3),
                (3, 4),
                (3, 5),
            ],
            &[1, 2, 3],
        );
        let mut blocked = vec![false; g.nodes.len()];
        let h = CondensationGraph::new(&g, 0, &gates, &blocked);
        assert_eq!(MinSetSolver::solve(&h, &[4, 5], 2), vec![vec![3]]);
        assert_eq!(
            MinSetSolver::solve(&h, &[4, 5], 1),
            vec![vec![1], vec![2], vec![3]]
        );
        blocked[3] = true;
        let o = CondensationGraph::new(&g, 0, &gates, &blocked);
        assert_eq!(MinSetSolver::solve(&o, &[4, 5], 2), vec![vec![1, 2]]);
        assert!(MinSetSolver::solve(&o, &[4, 4], 2).is_empty());
    }

    #[test]
    fn exact_family_matches_exhaustive_search_with_adjacent_gates() {
        let snap = build_demo_expedition();
        let mut g = DungeonGraph::from_map(&snap.map);
        let gates = topology(
            &mut g,
            &[
                (0, 4),
                (0, 2),
                (4, 1),
                (2, 3),
                (1, 5),
                (3, 5),
                (2, 6),
                (4, 7),
                (1, 8),
                (3, 8),
            ],
            &[1, 2, 3, 4],
        );
        let h = CondensationGraph::new(&g, 0, &gates, &vec![false; g.nodes.len()]);
        let targets = [5, 6, 7, 8];
        for required in 0..=4 {
            let mut expected = Vec::new();
            for mask in 0..16 {
                let mut blocked = gates.clone();
                let mut set = vec![];
                for (i, entry) in blocked.iter_mut().enumerate().take(5).skip(1) {
                    if mask & (1 << (i - 1)) != 0 {
                        set.push(i);
                        *entry = false;
                    }
                }
                let reach = g.bfs_reachable(0, &blocked);
                if targets.iter().filter(|&&n| reach[n]).count() >= required {
                    expected.push(set);
                }
            }
            let k = expected.iter().map(Vec::len).min().unwrap();
            expected.retain(|s| s.len() == k);
            expected.sort();
            assert_eq!(MinSetSolver::solve(&h, &targets, required), expected);
        }
    }

    #[test]
    fn two_entrances_to_a_loop_are_distinct_candidates() {
        let snap = build_demo_expedition();
        let mut g = DungeonGraph::from_map(&snap.map);
        let gates = topology(&mut g, &[(0, 1), (1, 3), (0, 2), (2, 3)], &[1, 2]);
        let access = BountyAccess::new(&g, 0, &gates, &vec![false; g.nodes.len()]);
        let mut loot = vec![0; g.nodes.len()];
        loot[3] = 2;
        let options = access.candidates(&loot, 4);
        assert!(
            options
                .iter()
                .all(|c| c.reachable[3] && c.quotas.len() == 1)
        );
        let mut entries: Vec<_> = options.into_iter().map(|c| c.gates).collect();
        entries.sort();
        assert_eq!(entries, vec![vec![1], vec![2]]);
    }

    #[test]
    fn deep_gate_must_pay_first_and_siblings_cannot_borrow() {
        let snap = build_demo_expedition();
        let mut g = DungeonGraph::from_map(&snap.map);
        let gates = topology(
            &mut g,
            &[(0, 1), (1, 2), (2, 3), (0, 4), (4, 5)],
            &[1, 2, 4],
        );
        let a = BountyAccess::new(&g, 0, &gates, &vec![false; g.nodes.len()]);
        assert_eq!(a.depth[3], 2);
        let mut loot = vec![0; g.nodes.len()];
        loot[3] = 6;
        loot[5] = 1;
        let c = a.candidates(&loot, 4).pop().unwrap();
        assert_eq!(c.gates, [2, 1]);
        assert!(!c.reachable[5]);
        assert_eq!(c.quotas[1].required, 4);
        loot[1] = 6;
        loot[3] = 1;
        assert_eq!(a.candidates(&loot, 4)[0].gates, [1]);
    }

    #[test]
    fn joint_min_set_enforces_must_and_counts_overlapping_choice_once() {
        let snap = build_demo_expedition();
        let mut g = DungeonGraph::from_map(&snap.map);
        let gates = topology(
            &mut g,
            &[(0, 1), (1, 4), (0, 2), (2, 5), (0, 3), (3, 6)],
            &[1, 2, 3],
        );
        let h = CondensationGraph::new(&g, 0, &gates, &vec![false; g.nodes.len()]);
        // Node 4 is both must-visit and one of the 3 interchangeable choices.
        assert_eq!(
            MinSetSolver::solve_joint(&h, &[4], &[4, 5, 6], 1),
            vec![vec![1]]
        );
        assert_eq!(
            MinSetSolver::solve_joint(&h, &[4], &[4, 5, 6], 2),
            vec![vec![1, 2], vec![1, 3]]
        );
    }
}
