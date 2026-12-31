//! Exhaustive reference planner for an undirected MapTopology. Separate the
//! order-independent objectives from the factorial visit-order enumeration.

use std::cmp::Reverse;
use std::collections::BTreeMap;

use super::curio_loot::{CurioLoot, LootOption, LootValue};
use super::{
    Knowledge, MapNode, MapTopology, PartyPosition, PartyState, QuestGoal, RoutePlan, TileAction,
    TileContent,
};
use crate::game::mash::encounter_matches_kill_goal;

type Interaction = (usize, Option<&'static str>);

struct Problem<'a> {
    map: &'a MapTopology,
    start: usize,
    mandatory: Vec<usize>,
    rooms: Vec<usize>,
    required_new: usize,
    hazards: Vec<usize>,
    obstacles: Vec<usize>,
}

impl<'a> Problem<'a> {
    fn new(map: &'a MapTopology, quest: &QuestGoal, start: usize) -> Self {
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

    fn feasible(&self, tree: &Tree) -> bool {
        self.mandatory.iter().all(|&i| tree.reaches(i))
            && self.rooms.iter().filter(|&&i| tree.reaches(i)).count() >= self.required_new
    }

    fn bfs(&self, source: usize, allowed: &[bool]) -> Tree {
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

struct Tree {
    distance: Vec<usize>,
    parent: Vec<usize>,
}

impl Tree {
    fn reaches(&self, node: usize) -> bool {
        self.distance[node] != usize::MAX
    }
}

// Enumerate subsets in place, without a machine-word limit on the set size.
fn subsets(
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

struct Baseline {
    hazards: Vec<usize>,
    tree: Tree,
}

// Stage 0. Obstacles are traversable even when they would require hand digging.
fn baselines(problem: &Problem) -> Vec<Baseline> {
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
            results.push(Baseline { hazards, tree });
        }
    });
    results
}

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

struct Curio {
    node: usize,
    // Supply slots are resolved once, before enumerating assignments.
    options: Vec<(LootOption, Option<usize>)>,
}

struct Inventory {
    amounts: Vec<usize>,
    shovel: usize,
    curios: Vec<Curio>,
}

impl Inventory {
    fn new(problem: &Problem, party: &PartyState, loot: &CurioLoot) -> Self {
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

struct Allocation<'a> {
    map: &'a MapTopology,
    allowed: &'a [bool],
    gate: &'a Gate<'a>,
    hazards_reachable: bool,
    hazards: usize,
    obstacles: usize,
    shovel: usize,
    winners: &'a mut Winners,
}

impl Allocation<'_> {
    fn enumerate(
        &mut self,
        curios: &[&Curio],
        stock: &mut [usize],
        taken: &mut Vec<Interaction>,
        value: LootValue,
    ) {
        if let Some((&curio, tail)) = curios.split_first() {
            self.enumerate(tail, stock, taken, value);
            for &(option, slot) in &curio.options {
                if let Some(i) = slot {
                    if stock[i] == 0 {
                        continue;
                    }
                    stock[i] -= 1;
                }
                taken.push((curio.node, option.supply));
                self.enumerate(tail, stock, taken, value + option.value);
                taken.pop();
                if let Some(i) = slot {
                    stock[i] += 1;
                }
            }
            return;
        }

        // Only a reachable H can be the actual encounter set of a walk.
        if !self.gate.passes(self.map, taken) || !self.hazards_reachable {
            return;
        }
        let score = Score {
            hand_digs: self.obstacles.saturating_sub(stock[self.shovel]),
            loot: Reverse(value),
            hazards: self.hazards,
        };
        if self.winners.best.is_none_or(|best| score < best) {
            self.winners.best = Some(score);
            self.winners.configs.clear();
        }
        if self.winners.best == Some(score) {
            self.winners.configs.push(Winner {
                allowed: self.allowed.to_vec(),
                obstacles: self.obstacles,
                taken: taken.clone(),
                remaining_shovels: stock[self.shovel],
            });
        }
    }
}

// Stage 1. Every feasible assignment includes the choice to skip each curio.
fn allocations(problem: &Problem, all: &[Baseline], mut inventory: Inventory) -> Winners {
    let mut allowed = vec![true; problem.map.nodes.len()];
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
            Allocation {
                map: problem.map,
                allowed: mask,
                gate: &gate,
                hazards_reachable: problem.hazards.iter().all(|&i| !mask[i] || tree.reaches(i)),
                hazards,
                obstacles,
                shovel: inventory.shovel,
                winners: &mut winners,
            }
            .enumerate(
                &curios,
                &mut inventory.amounts,
                &mut taken,
                LootValue::default(),
            );
        });
    });
    winners
}

// Stage 2. Pick exactly the missing rooms. For non-exploration quests the
// empty combination leaves the fixed mandatory targets unchanged.
fn combinations(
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

fn best_order(distances: &[usize], width: usize) -> Vec<usize> {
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

struct Trip {
    stops: Vec<usize>,
    trees: Vec<Tree>,
}

impl Trip {
    fn new(
        problem: &Problem,
        config: &Winner,
        objectives: &[usize],
        require_hazards: bool,
    ) -> Self {
        let mut stops = objectives.to_vec();
        stops.extend(config.taken.iter().map(|&(i, _)| i));
        if require_hazards {
            stops.extend(
                problem
                    .hazards
                    .iter()
                    .copied()
                    .filter(|&i| config.allowed[i]),
            );
        }
        stops.sort_unstable();
        stops.dedup();
        stops.retain(|&i| i != problem.start);
        stops.insert(0, problem.start);
        let trees = stops
            .iter()
            .map(|&i| problem.bfs(i, &config.allowed))
            .collect();
        Self { stops, trees }
    }

    fn distances(&self) -> Vec<usize> {
        self.trees
            .iter()
            .flat_map(|tree| self.stops.iter().map(|&i| tree.distance[i]))
            .collect()
    }

    fn path(&self, order: &[usize]) -> Vec<usize> {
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

    fn into_plan(self, map: &MapTopology) -> RoutePlan {
        let mut seen = vec![false; map.nodes.len()];
        let mut actions = Vec::new();
        let mut path = Vec::with_capacity(self.path.len());
        for i in self.path {
            let tile = &map.nodes[i].tile;
            path.push(tile.clone());
            if !seen[i] {
                seen[i] = true;
                if self.objectives.contains(&i) {
                    actions.push(TileAction::Objective { tile: tile.clone() });
                }
                if let Some(&(_, supply)) = self.taken.iter().find(|&&(u, _)| u == i) {
                    actions.push(TileAction::Curio {
                        tile: tile.clone(),
                        supply: supply.map(str::to_owned),
                    });
                }
            }
        }
        RoutePlan { path, actions }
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
                let trip = Trip::new(problem, config, objectives, false);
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
        let trip = Trip::new(problem, config, &objectives, false);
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
                    let exact = Trip::new(problem, config, &objectives, true);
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
    let current = position.current.as_ref()?;
    let start = map.nodes.iter().position(|node| &node.tile == current)?;
    let problem = Problem::new(map, quest, start);
    let all = baselines(&problem);
    all.first()?;
    let loot = CurioLoot::new(map, quest, party);
    let inventory = Inventory::new(&problem, party, &loot);
    let winners = allocations(&problem, &all, inventory);
    shortest_route(&problem, &all, &winners).map(|route| route.into_plan(map))
}

#[cfg(test)]
mod tests {
    use super::plan_bounty_raid;
    use crate::game::model::{
        Knowledge,
        TileContent::{self, *},
    };
    use crate::game::routing::{
        MapNode, MapTopology, PartyPosition, PartyState, QuestGoal, RoutePlan, TileAction, TileRef,
    };

    struct Raid {
        map: MapTopology,
        quest: QuestGoal,
        position: PartyPosition,
        party: PartyState,
    }

    fn tile(i: usize) -> TileRef {
        TileRef {
            area_id: "test".into(),
            tile_index: i,
        }
    }

    fn objective(i: usize) -> TileAction {
        TileAction::Objective { tile: tile(i) }
    }

    fn loot(i: usize, supply: Option<&str>) -> TileAction {
        TileAction::Curio {
            tile: tile(i),
            supply: supply.map(str::to_owned),
        }
    }

    fn path(plan: &RoutePlan) -> Vec<usize> {
        plan.path.iter().map(|t| t.tile_index).collect()
    }

    impl Raid {
        // Nodes default to corridors and the party starts without supplies.
        fn new(contents: &[TileContent], edges: &[(usize, usize)]) -> Self {
            let nodes = contents
                .iter()
                .enumerate()
                .map(|(i, &content)| MapNode {
                    tile: tile(i),
                    is_room: false,
                    is_secret: false,
                    is_entrance: i == 0,
                    knowledge: Knowledge::Unexplored,
                    content,
                    is_boss: content.is_boss(),
                    curio_id: None,
                    curio_is_quest: false,
                    curio_quest_supply: None,
                    encounter_monster_ids: vec![],
                })
                .collect();
            let mut adj = vec![vec![]; contents.len()];
            for &(a, b) in edges {
                adj[a].push(b);
                adj[b].push(a);
            }
            Self {
                map: MapTopology { nodes, adj },
                quest: QuestGoal {
                    dungeon_id: "crypts".into(),
                    difficulty: 3,
                    length: 1,
                    quest_type: "gather".into(),
                    goal_ids: vec![],
                },
                position: PartyPosition {
                    current: Some(tile(0)),
                    entrance_id: "test".into(),
                    last_room_id: None,
                    retreat_room: None,
                },
                party: PartyState {
                    supplies: Default::default(),
                    loot_slots: 0,
                    in_battle: false,
                    heroes: vec![],
                },
            }
        }

        fn line(contents: &[TileContent]) -> Self {
            let edges: Vec<_> = (1..contents.len()).map(|i| (i - 1, i)).collect();
            Self::new(contents, &edges)
        }

        fn curio(&mut self, i: usize, id: &str) {
            self.map.nodes[i].curio_id = Some(id.into());
        }

        fn supply(&mut self, id: &str, count: i32) {
            self.party.supplies.insert(id.into(), count);
        }

        fn solve(&self) -> Option<RoutePlan> {
            plan_bounty_raid(&self.map, &self.quest, &self.position, &self.party)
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
        use std::cmp::Reverse;
        use std::collections::BTreeMap;

        use super::{Raid, objective, path};
        use crate::game::model::{Knowledge, TileContent::*};
        use crate::game::routing::{
            MapTopology, TileAction,
            curio_loot::{CurioLoot, LootOption},
        };

        // Independent walk oracle for six-node gather maps. Node 0 is the
        // start, node 5 is the sole objective, and no quest item is needed.
        type Metrics = (
            usize,
            Reverse<i64>,
            Reverse<i64>,
            usize,
            usize,
            usize,
            usize,
        );
        type Picks = Vec<(usize, LootOption)>;

        fn walks(map: &MapTopology, at: usize, seen: u8, steps: usize, out: &mut Vec<(u8, usize)>) {
            let seen = seen | (1 << at);
            if seen & (1 << 5) != 0 {
                out.push((seen, steps));
            }
            // Every walk visits a connected set. A tour of a spanning tree
            // visits that same set in <= 2(n-1) steps, so longer walks cannot
            // improve any metric. Enumerate every prefix through that length.
            if steps < 2 * (map.nodes.len() - 1) {
                for &next in &map.adj[at] {
                    walks(map, next, seen, steps + 1, out);
                }
            }
        }

        struct Oracle<'a> {
            raid: &'a Raid,
            loot: CurioLoot,
            hazards: u8,
            obstacles: u8,
            minimum: usize,
            reachable: BTreeMap<u8, u8>,
        }

        impl<'a> Oracle<'a> {
            fn new(raid: &'a Raid, routes: &[(u8, usize)]) -> Self {
                let mut hazards = 0;
                let mut obstacles = 0;
                for (i, n) in raid.map.nodes.iter().enumerate().skip(1) {
                    if n.content.has_battle()
                        || (n.content == Trap
                            && matches!(n.knowledge, Knowledge::Hidden | Knowledge::Unexplored))
                    {
                        hazards |= 1 << i;
                    }
                    if n.content == Obstacle {
                        obstacles |= 1 << i;
                    }
                }
                // A full tree tour can reach every node in a baseline's
                // component. Union the observed walks instead of running BFS.
                let minimum = routes
                    .iter()
                    .map(|&(seen, _)| (seen & hazards).count_ones() as usize)
                    .min()
                    .unwrap();
                let mut reachable = BTreeMap::new();
                for &(seen, _) in routes {
                    let battles = seen & hazards;
                    if battles.count_ones() as usize == minimum {
                        *reachable.entry(battles).or_default() |= seen;
                    }
                }
                Self {
                    raid,
                    loot: CurioLoot::new(&raid.map, &raid.quest, &raid.party),
                    hazards,
                    obstacles,
                    minimum,
                    reachable,
                }
            }

            fn score(&self, seen: u8, steps: usize, picks: &Picks) -> Option<Metrics> {
                let battles = seen & self.hazards;
                let count = battles.count_ones() as usize;
                let contained = self.reachable.keys().any(|&m| m & battles == m);
                let enough = self.reachable.iter().any(|(&m, &reach)| {
                    if contained && m & battles != m {
                        return false;
                    }
                    let units: usize = picks
                        .iter()
                        .filter(|(i, _)| reach & (1 << i) == 0)
                        .map(|(i, _)| 1 + usize::from(self.raid.map.nodes[*i].is_room))
                        .sum();
                    units >= 2 * (count - self.minimum)
                });
                if !enough {
                    return None;
                }
                // Check inventory only after choosing the complete assignment.
                let mut stock = self.raid.party.supplies.clone();
                let (mut heirlooms, mut wealth, mut spent) = (0, 0, 0);
                for (_, choice) in picks {
                    if let Some(id) = choice.supply {
                        let amount = stock.get_mut(id)?;
                        *amount -= 1;
                        if *amount < 0 {
                            return None;
                        }
                        spent += 1;
                    }
                    heirlooms += choice.value.heirloom;
                    wealth += choice.value.wealth;
                }
                let obstacles = (seen & self.obstacles).count_ones() as usize;
                let used = obstacles.min(stock.get("shovel").copied().unwrap_or_default() as usize);
                Some((
                    obstacles - used,
                    Reverse(heirlooms),
                    Reverse(wealth),
                    count,
                    steps,
                    obstacles,
                    spent + used,
                ))
            }

            fn assignments(
                &self,
                seen: u8,
                steps: usize,
                i: usize,
                picks: &mut Picks,
                best: &mut Option<Metrics>,
            ) {
                if i == self.raid.map.nodes.len() {
                    if let Some(metrics) = self.score(seen, steps, picks)
                        && best.is_none_or(|prev| metrics < prev)
                    {
                        *best = Some(metrics);
                    }
                    return;
                }
                self.assignments(seen, steps, i + 1, picks, best);
                if seen & (1 << i) != 0 {
                    for &choice in self.loot.options(&self.raid.map.nodes[i]) {
                        picks.push((i, choice));
                        self.assignments(seen, steps, i + 1, picks, best);
                        picks.pop();
                    }
                }
            }

            fn planner_metrics(&self) -> Metrics {
                let plan = self.raid.plan();
                let route = path(&plan);
                assert_eq!(route[0], 0);
                assert!(
                    route
                        .windows(2)
                        .all(|w| self.raid.map.adj[w[0]].contains(&w[1]))
                );
                let seen = route.iter().fold(0u8, |mask, i| mask | (1 << i));
                assert!(route.contains(&5));
                assert!(plan.actions.contains(&objective(5)));
                let mut picks = Picks::new();
                for action in plan.actions {
                    if let TileAction::Curio { tile, supply } = action {
                        let i = tile.tile_index;
                        assert!(route.contains(&i) && !picks.iter().any(|&(j, _)| i == j));
                        let choice = self
                            .loot
                            .options(&self.raid.map.nodes[i])
                            .iter()
                            .find(|c| c.supply == supply.as_deref())
                            .expect("legal interaction");
                        picks.push((i, *choice));
                    }
                }
                self.score(seen, route.len() - 1, &picks)
                    .expect("planner returned an infeasible walk")
            }
        }

        #[test]
        fn matches_every_metric_of_exhaustive_walks_and_interactions() {
            let ring = [(0, 1), (1, 2), (2, 5), (5, 4), (4, 3), (3, 0)];
            for chord in [None, Some((2, 4)), Some((1, 3))] {
                let edges: Vec<_> = ring.into_iter().chain(chord).collect();
                for (left, cabinet, right, chest) in [
                    (Battle, Curio, Trap, Curio),
                    (Obstacle, Curio, Battle, Curio),
                    (Trap, Curio, Obstacle, Curio),
                    (Obstacle, Curio, Obstacle, Curio),
                    (Empty, BattleAndCurio, Obstacle, Curio),
                    (Obstacle, Curio, Empty, BattleAndCurio),
                    (Trap, BattleAndCurio, Battle, Curio),
                    (Empty, BattleAndCurio, Empty, BattleAndCurio),
                ] {
                    for (keys, shovels, antivenom) in [(0, 0, 0), (1, 0, 0), (0, 1, 1), (1, 1, 1)] {
                        let mut raid =
                            Raid::new(&[Empty, left, cabinet, right, chest, QuestRoom], &edges);
                        raid.curio(2, "locked_display_cabinet");
                        raid.curio(4, "heirloom_chest");
                        raid.map.nodes[2].is_room = true;
                        raid.supply("skeleton_key", keys);
                        raid.supply("shovel", shovels);
                        raid.supply("antivenom", antivenom);
                        let mut routes = Vec::new();
                        walks(&raid.map, 0, 0, 0, &mut routes);
                        let oracle = Oracle::new(&raid, &routes);
                        let mut best = None;
                        let mut picks = Picks::new();
                        for (seen, steps) in routes {
                            oracle.assignments(seen, steps, 0, &mut picks, &mut best);
                        }
                        assert_eq!(
                            oracle.planner_metrics(),
                            best.unwrap(),
                            "chord {chord:?}, branches {left:?}/{cabinet:?} and {right:?}/{chest:?}, keys {keys}, shovels {shovels}, antivenom {antivenom}"
                        );
                    }
                }
            }
        }
    }
}
