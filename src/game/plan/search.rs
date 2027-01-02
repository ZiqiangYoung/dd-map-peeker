//! Shared graph traversal, assignment enumeration and exhaustive tour primitives.

use std::cmp::Reverse;
use std::collections::BTreeMap;

use super::RoutePlan;
use super::loot::LootValue;
use super::problem::{Curio, CurioPick, Inventory, Problem};

/// Keep every item tied for the minimum key, in insertion order.
pub(super) struct MinSet<K, V> {
    best: Option<K>,
    values: Vec<V>,
}

impl<K, V> Default for MinSet<K, V> {
    fn default() -> Self {
        Self {
            best: None,
            values: Vec::new(),
        }
    }
}

impl<K: Ord, V> MinSet<K, V> {
    pub(super) fn push_with(&mut self, key: K, value: impl FnOnce() -> V) {
        match &self.best {
            Some(best) if key > *best => return,
            Some(best) if key == *best => {}
            _ => {
                self.best = Some(key);
                self.values.clear();
            }
        }
        self.values.push(value());
    }

    pub(super) fn into_values(self) -> Vec<V> {
        self.values
    }
}

pub(super) struct Tree<D = usize> {
    pub(super) distance: Vec<D>,
    pub(super) parent: Vec<usize>,
}

impl Tree {
    pub(super) fn bfs(adj: &[Vec<usize>], source: usize, allowed: &[bool]) -> Tree {
        let n = adj.len();
        let mut distance = vec![usize::MAX; n];
        let mut parent = vec![usize::MAX; n];
        let mut queue = Vec::with_capacity(n);
        queue.push(source);
        distance[source] = 0;
        let mut head = 0;
        while head < queue.len() {
            let u = queue[head];
            head += 1;
            for &v in &adj[u] {
                if allowed[v] && distance[v] == usize::MAX {
                    distance[v] = distance[u] + 1;
                    parent[v] = u;
                    queue.push(v);
                }
            }
        }
        Tree { distance, parent }
    }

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

/// Filter reachable curios in node order and expose only the remaining shovels
/// to the scoring callback. The scratch buffers are restored after each visit.
pub(super) fn visit_assignments(
    inventory: &Inventory,
    tree: &Tree,
    stock: &mut [usize],
    picks: &mut Vec<CurioPick>,
    mut visit: impl FnMut(usize, &[CurioPick], LootValue),
) {
    let curios: Vec<_> = inventory
        .curios
        .iter()
        .filter(|c| tree.reaches(c.node))
        .collect();
    enumerate_curios(
        &curios,
        stock,
        picks,
        LootValue::default(),
        &mut |stock, picks, loot| {
            visit(stock[inventory.shovel_slot], picks, loot);
        },
    );
}

/// Visit every inventory-feasible assignment, including skipping each curio.
/// The callback borrows the remaining stock and chosen interactions. Both
/// buffers are restored after each branch and reused throughout the traversal.
fn enumerate_curios(
    curios: &[&Curio],
    stock: &mut [usize],
    picks: &mut Vec<CurioPick>,
    value: LootValue,
    visit: &mut impl FnMut(&[usize], &[CurioPick], LootValue),
) {
    if let Some((&curio, tail)) = curios.split_first() {
        enumerate_curios(tail, stock, picks, value, visit);
        for &(option, slot) in &curio.options {
            if let Some(i) = slot {
                if stock[i] == 0 {
                    continue;
                }
                stock[i] -= 1;
            }
            picks.push(CurioPick {
                node: curio.node,
                supply: option.supply,
            });
            enumerate_curios(tail, stock, picks, value + option.value, visit);
            picks.pop();
            if let Some(i) = slot {
                stock[i] += 1;
            }
        }
    } else {
        visit(stock, picks, value);
    }
}

/// Enumerate each selection of `needed` rooms using `picked` as a scratch buffer.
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

/// Additive leg costs. The default is the cost of an empty walk.
pub(super) trait Distance: Copy + Ord + Default + std::ops::Add<Output = Self> {
    const MAX: Self;
    type RoomCost: Ord;
    fn room_cost(problem: &Problem, path: &[usize]) -> Self::RoomCost;
}

impl Distance for usize {
    const MAX: Self = usize::MAX;
    type RoomCost = ();
    fn room_cost(_: &Problem, _: &[usize]) {}
}

struct Permutations<'a, D, K, F> {
    distances: &'a [D],
    width: usize,
    best_cost: D,
    best: Option<K>,
    key: F,
}

impl<D: Distance, K: Ord, F: FnMut(&[usize]) -> K> Permutations<'_, D, K, F> {
    fn record(&mut self, order: &[usize], cost: D) {
        if cost <= self.best_cost {
            let candidate = (self.key)(order);
            if cost < self.best_cost || self.best.as_ref().is_none_or(|best| candidate < *best) {
                self.best_cost = cost;
                self.best = Some(candidate);
            }
        }
    }

    // All six tails are scored. Materialize the order only when recording
    // a new minimum or comparing equal-length walks.
    #[inline(always)]
    fn finish_three(&mut self, order: &mut [usize], depth: usize, tail: [usize; 3], cost: D) {
        if cost <= self.best_cost {
            let original = [order[depth], order[depth + 1], order[depth + 2]];
            order[depth..].copy_from_slice(&tail);
            self.record(order, cost);
            order[depth..].copy_from_slice(&original);
        }
    }

    fn visit(&mut self, order: &mut [usize], depth: usize, prev: usize, cost: D) {
        let row = prev * self.width;
        match order.len() - depth {
            0 => self.record(order, cost),
            1 => self.record(order, cost + self.distances[row + order[depth]]),
            2 => {
                let a = order[depth];
                let b = order[depth + 1];
                let ab = cost + self.distances[row + a] + self.distances[a * self.width + b];
                let ba = cost + self.distances[row + b] + self.distances[b * self.width + a];
                self.record(order, ab);
                order.swap(depth, depth + 1);
                self.record(order, ba);
                order.swap(depth, depth + 1);
            }
            3 => {
                let a = order[depth];
                let b = order[depth + 1];
                let c = order[depth + 2];
                let to_a = cost + self.distances[row + a];
                let to_b = cost + self.distances[row + b];
                let to_c = cost + self.distances[row + c];
                // Entering a room and leaving it may have different costs.
                let ab = self.distances[a * self.width + b];
                let ac = self.distances[a * self.width + c];
                let ba = self.distances[b * self.width + a];
                let bc = self.distances[b * self.width + c];
                let ca = self.distances[c * self.width + a];
                let cb = self.distances[c * self.width + b];
                self.finish_three(order, depth, [a, b, c], to_a + ab + bc);
                self.finish_three(order, depth, [a, c, b], to_a + ac + cb);
                self.finish_three(order, depth, [b, a, c], to_b + ba + ac);
                self.finish_three(order, depth, [b, c, a], to_b + bc + ca);
                self.finish_three(order, depth, [c, a, b], to_c + ca + ab);
                self.finish_three(order, depth, [c, b, a], to_c + cb + ba);
            }
            _ => {
                for i in depth..order.len() {
                    order.swap(depth, i);
                    let next = order[depth];
                    self.visit(order, depth + 1, next, cost + self.distances[row + next]);
                    order.swap(depth, i);
                }
            }
        }
    }
}

/// Enumerate every permutation of stop indices 1..width, starting at index 0.
pub(super) fn best_order(distances: &[usize], width: usize) -> Vec<usize> {
    best_order_by_key(distances, width, <[usize]>::to_vec)
}

/// Use the same full permutation traversal for different tie-breaks. Stop
/// indices and the tile paths between those stops need not sort the same way.
fn best_order_by_key<D: Distance, K: Ord>(
    distances: &[D],
    width: usize,
    key: impl FnMut(&[usize]) -> K,
) -> K {
    let mut order: Vec<_> = (1..width).collect();
    let mut search = Permutations {
        distances,
        width,
        best_cost: D::MAX,
        best: None,
        key,
    };
    search.visit(&mut order, 0, 0, D::default());
    search.best.expect("even an empty stop list has one order")
}

pub(super) struct Trip<D = usize> {
    pub(super) stops: Vec<usize>,
    pub(super) trees: Vec<Tree<D>>,
}

impl Trip {
    /// Include the start once, followed by the sorted union of all stops.
    /// All stops must be reachable from the start under `allowed`.
    pub(super) fn new(
        problem: &Problem,
        allowed: &[bool],
        objectives: &[usize],
        picks: &[CurioPick],
        extra_stops: impl IntoIterator<Item = usize>,
    ) -> Self {
        Self::with_trees(problem.start, objectives, picks, extra_stops, |i| {
            problem.bfs(i, allowed)
        })
    }
}

impl<D: Distance> Trip<D> {
    fn with_trees(
        start: usize,
        objectives: &[usize],
        picks: &[CurioPick],
        extra_stops: impl IntoIterator<Item = usize>,
        tree_from: impl Fn(usize) -> Tree<D>,
    ) -> Self {
        let mut stops = objectives.to_vec();
        stops.extend(picks.iter().map(|p| p.node));
        stops.extend(extra_stops);
        stops.sort_unstable();
        stops.dedup();
        stops.retain(|&i| i != start);
        stops.insert(0, start);
        let trees = stops.iter().copied().map(tree_from).collect();
        Self { stops, trees }
    }

    pub(super) fn distances(&self) -> Vec<D> {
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

pub(super) struct Allocation {
    pub allowed: Vec<bool>,
    pub obstacles: usize,
    pub shovels_left: usize,
    pub picks: Vec<CurioPick>,
    pub loot: LootValue,
}

impl Allocation {
    pub(super) fn new(
        allowed: &[bool],
        obstacles: usize,
        shovels_left: usize,
        picks: &[CurioPick],
        loot: LootValue,
    ) -> Self {
        Self {
            allowed: allowed.to_vec(),
            obstacles,
            shovels_left,
            picks: picks.to_vec(),
            loot,
        }
    }
}

/// Field order ranks actual walks. Callers break remaining ties by objectives and picks.
#[derive(PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct WalkScore<R = ()> {
    hand_digs: usize,
    room_cost: R,
    loot: Reverse<LootValue>,
    pub hazards: usize,
    steps: usize,
    obstacles: usize,
    supplies: usize,
    pub path: Vec<usize>,
}

impl<R> WalkScore<R> {
    /// Return the visited mask as well so a caller can check the actual hazards.
    pub(super) fn evaluate(
        problem: &Problem,
        config: &Allocation,
        path: Vec<usize>,
        room_cost: R,
    ) -> (Self, Vec<bool>) {
        let mut seen = vec![false; problem.nodes.len()];
        for &i in &path {
            seen[i] = true;
        }
        let hazards = problem.hazards.iter().filter(|&&i| seen[i]).count();
        let obstacles = problem.obstacles.iter().filter(|&&i| seen[i]).count();
        let hand_digs = obstacles.saturating_sub(config.shovels_left);
        let supplies =
            obstacles - hand_digs + config.picks.iter().filter(|p| p.supply.is_some()).count();
        let score = Self {
            hand_digs,
            room_cost,
            loot: Reverse(config.loot),
            hazards,
            steps: path.len() - 1,
            obstacles,
            supplies,
            path,
        };
        (score, seen)
    }
}

/// Group identical distance matrices, retaining every minimum-obstacle
/// configuration for the tile-path tie-break.
pub(super) fn solve_tours<D: Distance>(
    problem: &Problem,
    allocations: &[Allocation],
    tree_from: impl Fn(usize, &[bool]) -> Tree<D>,
) -> RoutePlan {
    let mut jobs = BTreeMap::new();
    for config in allocations {
        problem.visit_objective_sets(&config.allowed, |objectives| {
            let trip = Trip::with_trees(problem.start, objectives, &config.picks, [], |i| {
                tree_from(i, &config.allowed)
            });
            let key = (objectives.to_vec(), &config.picks, trip.distances());
            jobs.entry(key)
                .or_insert_with(MinSet::default)
                .push_with(config.obstacles, || (config, trip));
        });
    }

    let (walk, objectives, picks) = jobs
        .into_iter()
        .map(|((objectives, picks, distances), trips)| {
            // Within one job the loot is fixed. Any improvement in hand
            // digs would already occur with the exact obstacle subset.
            let trips = trips.into_values();
            let (_, first) = &trips[0];
            let walk = best_order_by_key(&distances, first.stops.len(), |order| {
                trips
                    .iter()
                    .map(|(config, trip)| {
                        let path = trip.path(order);
                        let room_cost = D::room_cost(problem, &path);
                        WalkScore::evaluate(problem, config, path, room_cost).0
                    })
                    .min()
                    .expect("each matrix has a minimum-obstacle configuration")
            });
            (walk, objectives, picks)
        })
        .min()
        .expect("a feasible minimum hazard set always admits a tour");
    problem.route(&walk.path, &objectives, picks)
}
