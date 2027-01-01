//! Shared quest model, minimum hazard baselines and exhaustive search primitives
//! for an undirected map. Planners supply their own feasibility gates and scores.

use std::collections::BTreeMap;

use super::curio_loot::{CurioLoot, LootOption, LootValue};
use super::{
    Knowledge, MapNode, MapTopology, PartyPosition, PartyState, QuestGoal, RoutePlan, TileAction,
    TileContent,
};
use crate::game::mash::encounter_matches_kill_goal;

pub(super) type Interaction = (usize, Option<&'static str>);

pub(super) fn resolve_start(map: &MapTopology, position: &PartyPosition) -> Option<usize> {
    let current = position.current.as_ref()?;
    map.nodes.iter().position(|node| &node.tile == current)
}

pub(super) struct Problem<'a> {
    pub(super) map: &'a MapTopology,
    pub(super) start: usize,
    pub(super) mandatory: Vec<usize>,
    pub(super) rooms: Vec<usize>,
    pub(super) required_new: usize,
    pub(super) hazards: Vec<usize>,
    pub(super) obstacles: Vec<usize>,
}

impl<'a> Problem<'a> {
    pub(super) fn new(map: &'a MapTopology, quest: &QuestGoal, start: usize) -> Self {
        let nodes = &map.nodes;
        let select = |predicate: &dyn Fn(&MapNode) -> bool| {
            nodes
                .iter()
                .enumerate()
                .filter_map(|(i, n)| predicate(n).then_some(i))
                .collect::<Vec<_>>()
        };
        let quest_tiles = || select(&|n| n.content.is_quest_content() || n.curio_is_quest);
        let bosses = || {
            select(&|n| {
                n.is_boss
                    || (n.content.has_battle()
                        && encounter_matches_kill_goal(&n.encounter_monster_ids, &quest.goal_ids))
            })
        };
        let targets = match quest.quest_type.as_str() {
            kind if kind.starts_with("kill_") => Some(bosses()),
            "cleanse" => Some(select(&|n| {
                n.is_room && !n.is_secret && n.content.has_battle()
            })),
            "gather" | "activate" => Some(quest_tiles()),
            "explore" => None,
            _ => {
                let bosses = bosses();
                let goals = if bosses.is_empty() {
                    quest_tiles()
                } else {
                    bosses
                };
                (!goals.is_empty()).then_some(goals)
            }
        };
        let mut rooms = Vec::new();
        let mut required_new = 0;
        if targets.is_none() {
            rooms = select(&|n| n.is_room && !n.is_secret);
            let total = rooms.len();
            rooms.retain(|&i| i != start && nodes[i].knowledge != Knowledge::Visited);
            required_new = (total * 9).div_ceil(10).saturating_sub(total - rooms.len());
        }

        let mut hazards = Vec::new();
        let mut obstacles = Vec::new();
        for (i, node) in nodes.iter().enumerate() {
            if i == start {
                continue;
            }
            if node.content.has_battle()
                || (node.content == TileContent::Trap && !node.knowledge.is_revealed())
            {
                hazards.push(i);
            } else if node.content == TileContent::Obstacle {
                obstacles.push(i);
            }
        }
        Self {
            map,
            start,
            mandatory: targets.unwrap_or_default(),
            rooms,
            required_new,
            hazards,
            obstacles,
        }
    }

    pub(super) fn feasible(&self, tree: &Tree) -> bool {
        self.mandatory.iter().all(|&i| tree.reaches(i))
            && self.rooms.iter().filter(|&&i| tree.reaches(i)).count() >= self.required_new
    }

    pub(super) fn bfs(&self, source: usize, allowed: &[bool]) -> Tree {
        let n = self.map.nodes.len();
        let mut distance = vec![usize::MAX; n];
        let mut parent = vec![usize::MAX; n];
        let mut queue = Vec::with_capacity(n);
        queue.push(source);
        distance[source] = 0;
        let mut head = 0;
        while head < queue.len() {
            let u = queue[head];
            head += 1;
            for &v in &self.map.adj[u] {
                if allowed[v] && distance[v] == usize::MAX {
                    distance[v] = distance[u] + 1;
                    parent[v] = u;
                    queue.push(v);
                }
            }
        }
        Tree { distance, parent }
    }
}

pub(super) struct Tree {
    pub(super) distance: Vec<usize>,
    pub(super) parent: Vec<usize>,
}

impl Tree {
    pub(super) fn reaches(&self, node: usize) -> bool {
        self.distance[node] != usize::MAX
    }
}

/// Enumerate subsets in place. Each callback receives the full map mask
/// with the entries in `nodes` set to the current subset's membership.
pub(super) fn subsets(
    nodes: &[usize],
    allowed: &mut [bool],
    count: usize,
    visit: &mut impl FnMut(&mut [bool], usize),
) {
    if let Some((&i, tail)) = nodes.split_first() {
        allowed[i] = false;
        subsets(tail, allowed, count, visit);
        allowed[i] = true;
        subsets(tail, allowed, count + 1, visit);
    } else {
        visit(allowed, count);
    }
}

/// A minimum feasible hazard set and the BFS run with all obstacles passable.
pub(super) struct Baseline {
    /// Node mask for this baseline. Only hazards outside the set are blocked.
    pub(super) allowed: Vec<bool>,
    pub(super) hazards: Vec<usize>,
    pub(super) tree: Tree,
}

/// Enumerate every hazard subset and return all minimum feasible sets (M_all).
/// An empty result means the quest is unreachable, while a zero-hazard quest
/// has one baseline with an empty hazard set.
pub(super) fn baselines(problem: &Problem) -> Vec<Baseline> {
    let mut allowed = vec![true; problem.map.nodes.len()];
    let mut minimum = usize::MAX;
    let mut results = Vec::new();
    subsets(&problem.hazards, &mut allowed, 0, &mut |mask, count| {
        let tree = problem.bfs(problem.start, mask);
        if problem.feasible(&tree) && count <= minimum {
            if count < minimum {
                minimum = count;
                results.clear();
            }
            let hazards = problem
                .hazards
                .iter()
                .copied()
                .filter(|&i| mask[i])
                .collect();
            results.push(Baseline {
                hazards,
                tree,
                allowed: mask.to_vec(),
            });
        }
    });
    results
}

pub(super) struct Curio {
    pub(super) node: usize,
    // Supply slots are resolved once, before enumerating assignments.
    options: Vec<(LootOption, Option<usize>)>,
}

pub(super) struct Inventory {
    pub(super) amounts: Vec<usize>,
    pub(super) shovel: usize,
    pub(super) curios: Vec<Curio>,
}

impl Inventory {
    pub(super) fn new(problem: &Problem, party: &PartyState, loot: &CurioLoot) -> Self {
        let mut stock = party.supplies.clone();
        for &i in &problem.mandatory {
            if let Some(id) = &problem.map.nodes[i].curio_quest_supply
                && let Some(n) = stock.get_mut(id)
            {
                *n = n.saturating_sub(1).max(0);
            }
        }
        stock.entry("shovel".into()).or_default();
        let slots: BTreeMap<_, _> = stock
            .keys()
            .enumerate()
            .map(|(i, k)| (k.as_str(), i))
            .collect();
        let amounts = stock.values().map(|&n| n.max(0) as usize).collect();
        let mut curios = Vec::new();
        for (node, tile) in problem.map.nodes.iter().enumerate() {
            let mut options = Vec::new();
            for &option in loot.options(tile) {
                let slot = match option.supply {
                    None => None,
                    Some(id) => match slots.get(id) {
                        Some(&index) => Some(index),
                        None => continue,
                    },
                };
                options.push((option, slot));
            }
            if !options.is_empty() {
                curios.push(Curio { node, options });
            }
        }
        Self {
            amounts,
            shovel: slots["shovel"],
            curios,
        }
    }
}

/// Visit every inventory-feasible assignment, including skipping each curio.
/// The callback borrows the remaining stock and chosen interactions. Both
/// buffers are restored after each branch and reused throughout the traversal.
pub(super) fn enumerate_curios(
    curios: &[&Curio],
    stock: &mut [usize],
    taken: &mut Vec<Interaction>,
    value: LootValue,
    visit: &mut impl FnMut(&[usize], &[Interaction], LootValue),
) {
    if let Some((&curio, tail)) = curios.split_first() {
        enumerate_curios(tail, stock, taken, value, visit);
        for &(option, slot) in &curio.options {
            if let Some(i) = slot {
                if stock[i] == 0 {
                    continue;
                }
                stock[i] -= 1;
            }
            taken.push((curio.node, option.supply));
            enumerate_curios(tail, stock, taken, value + option.value, visit);
            taken.pop();
            if let Some(i) = slot {
                stock[i] += 1;
            }
        }
    } else {
        visit(stock, taken, value);
    }
}

/// Append each selection of `needed` rooms to the fixed objectives in `picked`.
/// Call after checking feasibility so that `needed <= rooms.len()`.
pub(super) fn combinations(
    rooms: &[usize],
    needed: usize,
    picked: &mut Vec<usize>,
    visit: &mut impl FnMut(&[usize]),
) {
    if needed == 0 {
        visit(picked);
    } else {
        for i in 0..=rooms.len() - needed {
            picked.push(rooms[i]);
            combinations(&rooms[i + 1..], needed - 1, picked, visit);
            picked.pop();
        }
    }
}

struct Permutations<'a> {
    distances: &'a [usize],
    width: usize,
    best_steps: usize,
    best_order: Vec<usize>,
}

impl Permutations<'_> {
    fn record(&mut self, order: &[usize], steps: usize) {
        if steps < self.best_steps || (steps == self.best_steps && order < &self.best_order) {
            self.best_steps = steps;
            self.best_order.copy_from_slice(order);
        }
    }

    // Expand all six tails explicitly. The inner loop only needs to copy a
    // permutation when it becomes the new minimum or breaks a distance tie.
    #[inline(always)]
    fn finish_three(&mut self, order: &[usize], depth: usize, tail: [usize; 3], steps: usize) {
        if steps < self.best_steps
            || (steps == self.best_steps
                && (&order[..depth], &tail[..]) < self.best_order.split_at(depth))
        {
            self.best_steps = steps;
            self.best_order[..depth].copy_from_slice(&order[..depth]);
            self.best_order[depth..].copy_from_slice(&tail);
        }
    }

    fn visit(&mut self, order: &mut [usize], depth: usize, prev: usize, steps: usize) {
        let row = prev * self.width;
        match order.len() - depth {
            0 => self.record(order, steps),
            1 => self.record(order, steps + self.distances[row + order[depth]]),
            2 => {
                let a = order[depth];
                let b = order[depth + 1];
                let ab = steps + self.distances[row + a] + self.distances[a * self.width + b];
                let ba = steps + self.distances[row + b] + self.distances[b * self.width + a];
                self.record(order, ab);
                order.swap(depth, depth + 1);
                self.record(order, ba);
                order.swap(depth, depth + 1);
            }
            3 => {
                let a = order[depth];
                let b = order[depth + 1];
                let c = order[depth + 2];
                let to_a = steps + self.distances[row + a];
                let to_b = steps + self.distances[row + b];
                let to_c = steps + self.distances[row + c];
                // Distances are symmetric on the undirected topology.
                let ab = self.distances[a * self.width + b];
                let ac = self.distances[a * self.width + c];
                let bc = self.distances[b * self.width + c];
                self.finish_three(order, depth, [a, b, c], to_a + ab + bc);
                self.finish_three(order, depth, [a, c, b], to_a + ac + bc);
                self.finish_three(order, depth, [b, a, c], to_b + ab + ac);
                self.finish_three(order, depth, [b, c, a], to_b + bc + ac);
                self.finish_three(order, depth, [c, a, b], to_c + ac + ab);
                self.finish_three(order, depth, [c, b, a], to_c + bc + ab);
            }
            _ => {
                for i in depth..order.len() {
                    order.swap(depth, i);
                    let next = order[depth];
                    self.visit(order, depth + 1, next, steps + self.distances[row + next]);
                    order.swap(depth, i);
                }
            }
        }
    }
}

/// Enumerate every permutation of stop indices 1..width, starting at index 0.
pub(super) fn best_order(distances: &[usize], width: usize) -> Vec<usize> {
    let mut order: Vec<_> = (1..width).collect();
    let mut search = Permutations {
        distances,
        width,
        best_steps: usize::MAX,
        best_order: order.clone(),
    };
    search.visit(&mut order, 0, 0, 0);
    search.best_order
}

pub(super) struct Trip {
    pub(super) stops: Vec<usize>,
    pub(super) trees: Vec<Tree>,
}

impl Trip {
    /// Include the start once, followed by the sorted union of all stops.
    /// All stops must be reachable from the start under `allowed`.
    pub(super) fn new(
        problem: &Problem,
        allowed: &[bool],
        objectives: &[usize],
        taken: &[Interaction],
        extra_stops: impl IntoIterator<Item = usize>,
    ) -> Self {
        let mut stops = objectives.to_vec();
        stops.extend(taken.iter().map(|&(i, _)| i));
        stops.extend(extra_stops);
        stops.sort_unstable();
        stops.dedup();
        stops.retain(|&i| i != problem.start);
        stops.insert(0, problem.start);
        let trees = stops.iter().map(|&i| problem.bfs(i, allowed)).collect();
        Self { stops, trees }
    }

    pub(super) fn distances(&self) -> Vec<usize> {
        self.trees
            .iter()
            .flat_map(|tree| self.stops.iter().map(|&i| tree.distance[i]))
            .collect()
    }

    pub(super) fn path(&self, order: &[usize]) -> Vec<usize> {
        let mut path = vec![self.stops[0]];
        let mut prev = 0;
        for &next in order {
            let offset = path.len();
            let mut node = self.stops[next];
            while node != self.stops[prev] {
                path.push(node);
                node = self.trees[prev].parent[node];
            }
            path[offset..].reverse();
            prev = next;
        }
        path
    }
}

/// Emit actions on first arrival, with the objective before any loot at that tile.
pub(super) fn build_route_plan(
    map: &MapTopology,
    nodes: &[usize],
    objectives: &[usize],
    taken: &[Interaction],
) -> RoutePlan {
    let mut seen = vec![false; map.nodes.len()];
    let mut actions = Vec::new();
    let mut path = Vec::with_capacity(nodes.len());
    for &i in nodes {
        let tile = &map.nodes[i].tile;
        path.push(tile.clone());
        if !seen[i] {
            seen[i] = true;
            if objectives.contains(&i) {
                actions.push(TileAction::Objective { tile: tile.clone() });
            }
            if let Some(&(_, supply)) = taken.iter().find(|&&(u, _)| u == i) {
                actions.push(TileAction::Curio {
                    tile: tile.clone(),
                    supply: supply.map(str::to_owned),
                });
            }
        }
    }
    RoutePlan { path, actions }
}
