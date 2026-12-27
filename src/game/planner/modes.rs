//! Quest selection and policy for the three route modes.
use std::cmp::Reverse;
use std::collections::{HashSet, VecDeque};

use super::access::{BountyAccess, CondensationGraph, MinSetSolver};
use super::eval::{RouteEvaluator, RouteMetrics, RouteReport};
use super::routing::{PairwisePaths, VisitOrderSolver};
use super::supply::{self, Allocation, Stock};
use super::*;
use crate::game::model::AreaKind;

const EXACT_LIMIT: usize = 14;
const LOOP_ALTERNATIVES: usize = 12;
const MASK_CAPACITY: usize = u128::BITS as usize;

struct QuestRequirements {
    targets: QuestMap,
    nodes: Vec<usize>,
    required: usize,
    completed: bool,
    description: String,
    warnings: Vec<String>,
}

impl QuestRequirements {
    fn identify(ctx: &PlannerContext, start: usize, loc: &GameLocalization) -> Self {
        let snap = ctx.snap;
        let quest = snap.quest_type.as_str();
        let is_objective =
            |n: &NodeMeta| n.content.is_quest_content() || n.curio.is_some_and(|c| c.is_quest);
        let kind = match quest {
            q if q.starts_with("kill_") => WaypointKind::Boss,
            "cleanse" => WaypointKind::CleanseBattle,
            "gather" | "activate" => WaypointKind::Quest,
            "explore" => WaypointKind::ExploreRoom,
            _ if ctx.nodes.iter().any(|n| n.is_boss) => WaypointKind::Boss,
            _ if ctx.nodes.iter().any(is_objective) => WaypointKind::Quest,
            _ => WaypointKind::ExploreRoom,
        };
        let mut targets = QuestMap::new();
        let mut nodes = Vec::new();
        let mut rooms = 0;
        let mut visited = 0;
        for (i, n) in ctx.nodes.iter().enumerate() {
            let id = ctx.graph.nodes[i];
            let label = || area_short_label(snap, id.area_id);
            let mut recommended_supply = None;
            let (title, detail) = match kind {
                WaypointKind::Boss if n.is_boss => (
                    format!("Boss · {}", label()),
                    n.encounter_summary
                        .unwrap_or(if quest.starts_with("kill_") {
                            "Boss 战"
                        } else {
                            "剧情 Boss"
                        })
                        .into(),
                ),
                WaypointKind::CleanseBattle
                    if id.is_room && !n.is_secret && n.content.has_battle() =>
                {
                    (
                        format!("清剿 · {}", label()),
                        n.encounter_summary.unwrap_or(n.content.label_zh()).into(),
                    )
                }
                WaypointKind::Quest if is_objective(n) => {
                    recommended_supply = n.curio.and_then(|c| c.quest_supply.clone());
                    let detail = match recommended_supply.as_deref() {
                        Some(s) => format!("用{}", loc.supply_name(s)),
                        None => match quest {
                            "activate" => "激活",
                            "gather" => "拾取",
                            _ => n.content.label_zh(),
                        }
                        .into(),
                    };
                    (
                        n.curio
                            .map_or_else(|| "任务目标".into(), |c| c.name.clone()),
                        detail,
                    )
                }
                WaypointKind::ExploreRoom if id.is_room && !n.is_secret && id.vec_pos == 0 => {
                    rooms += 1;
                    if n.knowledge == Knowledge::Visited || id.area_id == snap.in_area {
                        visited += 1;
                        continue;
                    }
                    (format!("探索 {}", label()), n.content.label_zh().into())
                }
                _ => continue,
            };
            nodes.push(i);
            targets.insert(
                i,
                TargetSpec {
                    kind,
                    title,
                    detail,
                    recommended_supply,
                },
            );
        }

        let required = if kind == WaypointKind::ExploreRoom {
            (rooms * 9usize).div_ceil(10).saturating_sub(visited)
        } else {
            nodes.len()
        };
        let description = match quest {
            q if q.starts_with("kill_") => "击杀 Boss".into(),
            "cleanse" => format!("清理 {required} 处房间战斗"),
            "activate" => format!("激活 {required} 处任务奇物"),
            "gather" => format!("收集 {required} 处任务物品"),
            "explore" => format!("探索 90% 房间 ({visited}/{rooms})"),
            _ => snap.quest_type_name.clone(),
        };
        let mut warnings = Vec::new();
        if required == 0 {
            nodes.clear();
        } else {
            let tree = ctx.graph.bfs(start);
            nodes.retain(|&n| tree.dist[n] != i64::MAX);
            if nodes.len() < targets.len() {
                warnings.push("部分任务目标在当前地图拓扑中无法连通，已仅规划可达目标。".into());
            }
        }
        targets.retain(|n, _| nodes.contains(n));
        Self {
            targets,
            required: required.min(nodes.len()),
            nodes,
            completed: required == 0,
            description,
            warnings,
        }
    }

    fn terminal(&self) -> Option<usize> {
        (self.boss() && self.nodes.len() == 1).then(|| self.nodes[0])
    }

    fn boss(&self) -> bool {
        self.targets.values().any(|q| q.kind == WaypointKind::Boss)
    }

    fn eval_constraints(&self) -> (&[usize], &[usize], usize) {
        if self.required == self.nodes.len() {
            (&self.nodes, &[], 0)
        } else {
            (&[], &self.nodes, self.required)
        }
    }
}

fn area_short_label(snap: &ExpeditionSnapshot, area_id: &str) -> String {
    let Some(area) = snap.map.areas.get(area_id) else {
        return area_id.to_string();
    };
    if area.is_secret {
        return "隐藏房".into();
    }
    if area.kind == AreaKind::Room {
        return format!("房间 {}", area.room_badge());
    }
    if let Some((a, b)) = &area.endpoints {
        let la = snap
            .map
            .areas
            .get(a)
            .map(|r| r.room_badge().to_string())
            .unwrap_or_else(|| a.clone());
        let lb = snap
            .map
            .areas
            .get(b)
            .map(|r| r.room_badge().to_string())
            .unwrap_or_else(|| b.clone());
        return format!("走廊 {la}↔{lb}");
    }
    area_id.to_string()
}

struct Problem<'a> {
    ctx: &'a PlannerContext<'a>,
    start: usize,
    quest: QuestRequirements,
    hazards: Vec<bool>,
    obstacles: Vec<bool>,
}

struct Route {
    path: Vec<usize>,
    allocation: Allocation,
}

pub(super) fn plan(
    ctx: &PlannerContext,
    start: usize,
    mode: PlanMode,
    loc: &GameLocalization,
) -> AutoRoutePlan {
    let report = RouteReport { ctx, mode, loc };
    let quest = QuestRequirements::identify(ctx, start, loc);
    if quest.completed && mode == PlanMode::FastestQuest {
        return report.empty_plan(
            start,
            true,
            true,
            format!("{}：已完成", quest.description),
            vec![],
        );
    }
    if !quest.completed && quest.required == 0 {
        return report.empty_plan(
            start,
            false,
            false,
            "无法找到通往剩余任务目标的可行路径。".into(),
            quest.warnings,
        );
    }
    let problem = Problem {
        ctx,
        start,
        quest,
        hazards: (0..ctx.nodes.len())
            .map(|i| i != start && ctx.has_combat_hazard(i))
            .collect(),
        obstacles: (0..ctx.nodes.len())
            .map(|i| i != start && ctx.is_obstacle(i))
            .collect(),
    };
    let (minimum, route) = match mode {
        PlanMode::FastestQuest => (0, problem.fastest()),
        PlanMode::SafeMaxProfit => (0, problem.safe()),
        PlanMode::BountyRaid => problem.bounty(),
    };
    let q = problem.quest;
    let Some(route) = route.filter(|r| !q.completed || !r.allocation.chosen.is_empty()) else {
        let summary = if q.completed {
            format!("{}：已完成，可直接回城", q.description)
        } else {
            match mode {
                PlanMode::FastestQuest => "未能生成任务路线。",
                PlanMode::SafeMaxProfit => "未能生成潜行搜刮路线。",
                PlanMode::BountyRaid => "未能生成赏金攻坚路线。",
            }
            .into()
        };
        return report.empty_plan(start, q.completed, q.completed, summary, q.warnings);
    };
    let mut plan = report.build(
        &route.path,
        &route.allocation,
        &q.targets,
        &q.description,
        q.warnings,
        minimum,
    );
    plan.completed = q.completed;
    plan
}

fn restrict(mut blocked: Vec<bool>, gates: &[bool], allowed: &[usize]) -> Vec<bool> {
    for (b, &gate) in blocked.iter_mut().zip(gates) {
        *b |= gate;
    }
    for &n in allowed {
        blocked[n] = false;
    }
    blocked
}

impl Problem<'_> {
    fn minimum_sets(&self, gates: &[bool], blocked: &[bool]) -> Vec<Vec<usize>> {
        let zones = CondensationGraph::new(&self.ctx.graph, self.start, gates, blocked);
        MinSetSolver::solve(&zones, &self.quest.nodes, self.quest.required)
    }

    fn hazard_limits(&self) -> impl Iterator<Item = Vec<bool>> {
        let empty = vec![false; self.ctx.nodes.len()];
        self.minimum_sets(&self.hazards, &empty)
            .into_iter()
            .map(move |allowed| restrict(empty.clone(), &self.hazards, &allowed))
    }

    fn fastest(&self) -> Option<Route> {
        let q = &self.quest;
        let (eval_must, eval_choice, eval_choice_count) = q.eval_constraints();
        let mut best = None;
        for hazards in self.hazard_limits() {
            for allowed in self.minimum_sets(&self.obstacles, &hazards) {
                let blocked = restrict(hazards.clone(), &self.obstacles, &allowed);
                let reached = self.ctx.graph.bfs_reachable(self.start, &blocked);
                let reachable_quest: Vec<_> =
                    q.nodes.iter().copied().filter(|&n| reached[n]).collect();
                if reachable_quest.len() < q.required {
                    continue;
                }
                let (must, choice, choice_count) = if q.required == q.nodes.len() {
                    (reachable_quest, Vec::new(), 0)
                } else {
                    (Vec::new(), reachable_quest, q.required)
                };
                let stops = Stops {
                    must,
                    choice,
                    choice_count,
                    ends: Some(&q.nodes),
                    profit: None,
                };
                for path in stops.paths(self.ctx, self.start, &blocked) {
                    let Some(metrics) = RouteEvaluator(self.ctx).evaluate(
                        &path,
                        eval_must,
                        eval_choice,
                        eval_choice_count,
                        Some(&q.nodes),
                    ) else {
                        continue;
                    };
                    let key = metrics.fastest_loss_key();
                    if best.as_ref().is_none_or(|(old, _)| key < *old) {
                        best = Some((key, path));
                    }
                }
            }
        }
        let (_, path) = best?;
        let allocation = supply::allocate_path_interactions(
            self.ctx,
            PlanMode::FastestQuest,
            &path,
            &q.targets,
            &[],
        );
        Some(Route { path, allocation })
    }

    fn rank(&self, m: &RouteMetrics, a: &Allocation) -> i64 {
        m.route_rank(
            a.total_routing_weight,
            self.ctx.snap.supply_count("shovel").max(0) as usize,
        )
    }

    fn safe(&self) -> Option<Route> {
        let q = &self.quest;
        let (eval_must, eval_choice, eval_choice_count) = q.eval_constraints();
        let ends = (!q.completed).then_some(q.nodes.as_slice());
        let mut best = None;
        for hazards in self.hazard_limits() {
            for path in self.profit_paths(&hazards, &[], ends) {
                let (path, allocation) = supply::allocate_and_trim_path(
                    self.ctx,
                    PlanMode::SafeMaxProfit,
                    path,
                    &q.targets,
                    &[],
                );
                let Some(m) = RouteEvaluator(self.ctx).evaluate(
                    &path,
                    eval_must,
                    eval_choice,
                    eval_choice_count,
                    ends,
                ) else {
                    continue;
                };
                let rank = self.rank(&m, &allocation);
                if q.completed && (rank <= 0 || m.combat_hazards() != 0) {
                    continue;
                }
                let key = (m.combat_hazards(), Reverse(rank), m.total_steps);
                if best.as_ref().is_none_or(|(old, _)| key < *old) {
                    best = Some((key, Route { path, allocation }));
                }
            }
        }
        best.map(|(_, route)| route)
    }

    fn bounty(&self) -> (usize, Option<Route>) {
        let ctx = self.ctx;
        let q = &self.quest;
        let empty = vec![false; ctx.nodes.len()];
        let min_sets = self.minimum_sets(&self.hazards, &empty);
        let Some(minimum) = min_sets.first().map(Vec::len) else {
            return (0, None);
        };
        let ends = q.boss().then_some(q.nodes.as_slice());
        let (stock, _) = supply::reserve(ctx, &q.nodes, &q.targets, 0);
        let (eval_must, eval_choice, eval_choice_count) = q.eval_constraints();
        let mut excluded = vec![false; ctx.nodes.len()];
        if let Some(end) = q.terminal() {
            excluded[end] = true;
        }
        let mut path_cache = HashMap::new();
        let mut attempted = HashSet::new();
        let mut best = None;

        for mandatory_list in &min_sets {
            let mandatory: HashSet<usize> = mandatory_list.iter().copied().collect();
            let optional: Vec<_> = self
                .hazards
                .iter()
                .enumerate()
                .map(|(i, &h)| h && !mandatory.contains(&i))
                .collect();
            let access = BountyAccess::new(&ctx.graph, self.start, &optional, &excluded);
            let potential: Vec<_> = access
                .depth
                .iter()
                .enumerate()
                .map(|(i, &d)| {
                    if d > 0 && d < usize::MAX && available(ctx.nodes[i].profile, &stock) {
                        ctx.bounty_loot_units(i)
                    } else {
                        0
                    }
                })
                .collect();

            // A failed allocation can only shrink the set of credited pickups.
            // Rebuild the affected access choices with those actual yields.
            let mut pending = VecDeque::from([potential]);
            while let Some(loot) = pending.pop_front() {
                for candidate in access.candidates(&loot, LOOP_ALTERNATIVES) {
                    let gated: Vec<_> = loot
                        .iter()
                        .enumerate()
                        .filter_map(|(i, &units)| {
                            (units > 0 && candidate.reachable[i]).then_some(i)
                        })
                        .collect();
                    let mut allowed_hazards = mandatory_list.clone();
                    allowed_hazards.extend_from_slice(&candidate.gates);
                    allowed_hazards.sort_unstable();
                    allowed_hazards.dedup();
                    let mut quota_sig: Vec<(Vec<usize>, usize)> = candidate
                        .quotas
                        .iter()
                        .map(|quota| {
                            let mut nodes = quota.nodes.clone();
                            nodes.sort_unstable();
                            (nodes, quota.required)
                        })
                        .collect();
                    quota_sig.sort_unstable();
                    if !attempted.insert((allowed_hazards.clone(), gated.clone(), quota_sig)) {
                        continue;
                    }
                    let paths = path_cache
                        .entry((allowed_hazards.clone(), gated.clone()))
                        .or_insert_with(|| {
                            let mut blocked: Vec<_> =
                                candidate.reachable.iter().map(|&yes| !yes).collect();
                            if let Some(end) = q.terminal() {
                                blocked[end] = false;
                            }
                            self.profit_paths(&blocked, &gated, ends)
                        });
                    for path in paths.iter() {
                        // The first matching has no quota bonuses. Only branches
                        // left short by that matching trigger targeted retries.
                        let (path, allocation) = supply::allocate_and_trim_path(
                            ctx,
                            PlanMode::BountyRaid,
                            path.clone(),
                            &q.targets,
                            &candidate.quotas,
                        );
                        if allocation.deficits.iter().any(|&missing| missing > 0) {
                            let mut actual = vec![0; loot.len()];
                            for &n in allocation.chosen.keys() {
                                actual[n] = loot[n];
                            }
                            if actual != loot && !pending.contains(&actual) {
                                pending.push_back(actual);
                            }
                            continue;
                        }
                        let mut must = eval_must.to_vec();
                        for &g in &gated {
                            if allocation.chosen.contains_key(&g) && !must.contains(&g) {
                                must.push(g);
                            }
                        }
                        let Some(m) = RouteEvaluator(ctx).evaluate(
                            &path,
                            &must,
                            eval_choice,
                            eval_choice_count,
                            ends,
                        ) else {
                            continue;
                        };
                        if path.iter().skip(1).any(|&n| {
                            ctx.has_combat_hazard(n) && allowed_hazards.binary_search(&n).is_err()
                        }) {
                            continue;
                        }
                        let key = (
                            Reverse(self.rank(&m, &allocation)),
                            m.total_steps,
                            m.combat_hazards(),
                        );
                        if best.as_ref().is_none_or(|(old, _)| key < *old) {
                            best = Some((key, Route { path, allocation }));
                        }
                    }
                }
            }
        }
        (minimum, best.map(|(_, route)| route))
    }

    /// Compare obstacle permissions rather than pricing every crossing of a
    /// cleared obstacle. A path using fewer permissions also competes in its
    /// own smaller subgraph with the corresponding shovels available for loot.
    fn profit_paths(
        &self,
        blocked: &[bool],
        gated: &[usize],
        ends: Option<&[usize]>,
    ) -> Vec<Vec<usize>> {
        let ctx = self.ctx;
        let q = &self.quest;
        let reached = ctx.graph.bfs_reachable(self.start, blocked);
        let obstacles: Vec<_> = (0..ctx.nodes.len())
            .filter(|&i| self.obstacles[i] && reached[i])
            .collect();
        let mut variants = Vec::new();
        if obstacles.len() <= 6 {
            for mask in 0usize..1 << obstacles.len() {
                let mut closed = blocked.to_vec();
                for (i, &n) in obstacles.iter().enumerate() {
                    closed[n] = mask & (1 << i) == 0;
                }
                variants.push((closed, mask.count_ones() as usize, 0));
            }
        } else {
            // Bound the number of distance tables on very obstructed maps.
            // Retain minimum-obstacle alternatives as well as both marginal
            // prices so that a cheap first shovel cannot hide a hand dig.
            let (q_must, q_choice, q_choice_count) = q.eval_constraints();
            let mut must = q_must.to_vec();
            for &n in gated {
                if !must.contains(&n) {
                    must.push(n);
                }
            }
            let zones = CondensationGraph::new(&ctx.graph, self.start, &self.obstacles, blocked);
            for allowed in MinSetSolver::solve_joint(&zones, &must, q_choice, q_choice_count)
                .into_iter()
                .take(16)
            {
                variants.push((
                    restrict(blocked.to_vec(), &self.obstacles, &allowed),
                    allowed.len(),
                    0,
                ));
            }
            variants.push((blocked.to_vec(), 0, 35));
            variants.push((blocked.to_vec(), obstacles.len(), 200));
        }
        let mut results = Vec::new();
        for (mut closed, count, price) in variants {
            if let Some(end) = q.terminal() {
                closed[end] = true;
            }
            let mut reach = ctx.graph.bfs_reachable(self.start, &closed);
            if let Some(end) = q.terminal() {
                closed[end] = false;
                reach[end] = self.start == end || ctx.graph.adj[end].iter().any(|&n| reach[n]);
            }
            let reachable_quest: Vec<_> = q.nodes.iter().copied().filter(|&n| reach[n]).collect();
            if reachable_quest.len() < q.required || gated.iter().any(|&n| !reach[n]) {
                continue;
            }
            let (mut must, choice, choice_count) = if q.required == q.nodes.len() {
                (reachable_quest, Vec::new(), 0)
            } else {
                (Vec::new(), reachable_quest, q.required)
            };
            for &n in gated {
                if !must.contains(&n) {
                    must.push(n);
                }
            }
            let mut reserve_nodes = must.clone();
            for &n in &choice {
                if !reserve_nodes.contains(&n) {
                    reserve_nodes.push(n);
                }
            }
            let (stock, _) = supply::reserve(ctx, &reserve_nodes, &q.targets, count);
            let stops = Stops {
                must,
                choice,
                choice_count,
                ends,
                profit: Some(ProfitSearch {
                    stock: &stock,
                    reach: &reach,
                    price,
                    terminal: q.terminal(),
                }),
            };
            for path in stops.paths(ctx, self.start, &closed) {
                if !results.contains(&path) {
                    results.push(path);
                }
            }
        }
        results
    }
}

fn available(profile: CurioYieldProfile, stock: &Stock) -> bool {
    profile.bare.is_actionable()
        || [profile.rec, profile.alt]
            .into_iter()
            .flatten()
            .any(|(id, out)| stock.get(id).is_some_and(|&n| n > 0) && out.is_actionable())
}

struct Stops<'a> {
    must: Vec<usize>,
    choice: Vec<usize>,
    choice_count: usize,
    ends: Option<&'a [usize]>,
    profit: Option<ProfitSearch<'a>>,
}

struct ProfitSearch<'a> {
    stock: &'a Stock,
    reach: &'a [bool],
    price: i64,
    terminal: Option<usize>,
}

fn mask_for(nodes: &[usize], predicate: impl Fn(usize) -> bool) -> u128 {
    nodes
        .iter()
        .enumerate()
        .fold(0, |mask, (i, &n)| mask | (u128::from(predicate(n)) << i))
}

impl Stops<'_> {
    fn core_nodes(&self) -> Vec<usize> {
        let mut core = Vec::with_capacity(self.must.len() + self.choice.len());
        for &n in self.must.iter().chain(&self.choice) {
            if !core.contains(&n) {
                core.push(n);
            }
        }
        core
    }

    fn paths(&self, ctx: &PlannerContext, start: usize, blocked: &[bool]) -> Vec<Vec<usize>> {
        let core = self.core_nodes();
        let mut optional = Vec::new();
        if let Some(search) = &self.profit {
            for (n, meta) in ctx.nodes.iter().enumerate() {
                if search.reach[n] && available(meta.profile, search.stock) && !core.contains(&n) {
                    optional.push(n);
                }
            }
        }
        let core_len = core.len();
        if core_len > MASK_CAPACITY {
            return self.oversized(ctx, start, blocked, &core);
        }
        if optional.is_empty() || core_len == MASK_CAPACITY {
            return self.solve(ctx, start, blocked, &core, core_len);
        }
        // Keep every core point in each batch. Even on oversized maps
        // every pickup gets a chance to compete against the quest skeleton.
        let mut paths = Vec::new();
        for batch in optional.chunks(MASK_CAPACITY - core_len) {
            let mut nodes = core.clone();
            nodes.extend_from_slice(batch);
            paths.extend(self.solve(ctx, start, blocked, &nodes, core_len));
        }
        paths
    }

    fn solve(
        &self,
        ctx: &PlannerContext,
        start: usize,
        blocked: &[bool],
        nodes: &[usize],
        core_len: usize,
    ) -> Vec<Vec<usize>> {
        let points = std::iter::once(start)
            .chain(nodes.iter().copied())
            .collect();
        let paths = match &self.profit {
            None => PairwisePaths::unweighted(&ctx.graph, points, blocked),
            Some(search) => {
                let cost = |n: usize| {
                    (!blocked[n]).then_some(4 + if ctx.is_obstacle(n) { search.price } else { 0 })
                };
                match search.terminal {
                    Some(end) => PairwisePaths::weighted_to_terminal(&ctx.graph, points, cost, end),
                    None => PairwisePaths::weighted(&ctx.graph, points, cost),
                }
            }
        };
        let end_mask = self.ends.map(|ends| mask_for(nodes, |n| ends.contains(&n)));
        let must_mask = mask_for(nodes, |n| self.must.contains(&n));
        let choice_mask = mask_for(nodes, |n| self.choice.contains(&n));
        let stock = self.profit.as_ref().map(|search| search.stock);
        let values = stock
            .filter(|_| nodes.len() <= EXACT_LIMIT)
            .map(|stock| supply::subset_routing_weights(ctx, nodes, stock));
        let solver = VisitOrderSolver {
            paths: &paths,
            must_mask,
            choice_mask,
            choice_count: self.choice_count,
            allowed_end_mask: end_mask,
            subset_value: values.as_deref(),
            top_k: if nodes.len() <= 9 { 8 } else { 2 },
        };
        let orders = if nodes.len() <= EXACT_LIMIT {
            solver.exact()
        } else if let Some(stock) = stock {
            let mut value = supply::routing_value(ctx, nodes, stock);
            let deviation = (0..nodes.len()).map(|i| value(1 << i)).max();
            let mut orders = solver.heuristic(&mut value, deviation);
            // If just the optional loot made this a large problem, also
            // try exact quest skeletons. Prefix indices survive projection.
            if core_len > 0 && core_len <= EXACT_LIMIT {
                let skeleton = paths.submatrix(&(0..=core_len).collect::<Vec<_>>());
                let core = VisitOrderSolver {
                    paths: &skeleton,
                    ..solver
                };
                for mut order in core.exact() {
                    solver.insert_profit_stops(&mut order, &mut value, deviation);
                    orders.push(order);
                }
            }
            orders
        } else {
            solver.heuristic(&mut |_| 0, None)
        };
        orders
            .into_iter()
            .filter_map(|order| paths.stitch(&order))
            .collect()
    }

    /// Beyond the coverage mask capacity, keep all required points. Select
    /// the nearest uncovered one at each step, reserving a permitted finish.
    fn oversized(
        &self,
        ctx: &PlannerContext,
        start: usize,
        blocked: &[bool],
        core: &[usize],
    ) -> Vec<Vec<usize>> {
        let mut path = vec![start];
        let mut visited = HashSet::from([start]);
        let finish = self.ends.and_then(|ends| {
            ends.iter()
                .copied()
                .find(|&n| !blocked[n] && core.contains(&n))
        });
        let mut transit = blocked.to_vec();
        if let Some(end) = self.profit.as_ref().and_then(|p| p.terminal) {
            transit[end] = true;
        }
        loop {
            let need_must = self
                .must
                .iter()
                .any(|&n| !visited.contains(&n) && Some(n) != finish);
            let choice_done = self
                .choice
                .iter()
                .filter(|&&n| visited.contains(&n) || Some(n) == finish)
                .count()
                >= self.choice_count;
            if !need_must && choice_done {
                break;
            }
            let tree = ctx.graph.bfs_allowed(*path.last().unwrap(), &transit);
            let pool = if need_must { &self.must } else { &self.choice };
            let Some(next) = pool
                .iter()
                .copied()
                .filter(|n| !visited.contains(n) && Some(*n) != finish)
                .min_by_key(|&n| tree.dist[n])
            else {
                return vec![];
            };
            let Some(leg) = tree.reconstruct_path(next) else {
                return vec![];
            };
            visited.extend(leg.iter().copied());
            path.extend(leg.into_iter().skip(1));
        }
        if let Some(end) = finish {
            let tree = ctx.graph.bfs_allowed(*path.last().unwrap(), blocked);
            let Some(leg) = tree.reconstruct_path(end) else {
                return vec![];
            };
            path.extend(leg.into_iter().skip(1));
        }
        vec![path]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::demo::build_demo_expedition;

    fn corridor() -> ExpeditionSnapshot {
        let mut snap = build_demo_expedition();
        snap.in_area = "rm_a".into();
        snap.map
            .areas
            .retain(|id, _| matches!(id.as_str(), "rm_a" | "cr_a" | "rm_b"));
        snap
    }

    #[test]
    fn one_shovel_does_not_discount_a_second_obstacle() {
        let mut snap = corridor();
        snap.supplies.get_mut("shovel").unwrap().amount = 1;
        snap.map.areas.get_mut("rm_b").unwrap().tiles[0].content = TileContent::QuestRoom;
        let direct = snap.map.areas.get_mut("cr_a").unwrap();
        let mut bypass = direct.clone();
        direct.tiles[1].content = TileContent::Obstacle;
        direct.tiles[4].content = TileContent::Obstacle;
        bypass.id = "detour".into();
        let exit = bypass.tiles.pop().unwrap();
        // Twenty extra steps cost more than two shovel digs, but less
        // than a shovel dig followed by a hand dig.
        bypass.tiles.resize(25, bypass.tiles[3].clone());
        bypass.tiles.push(exit);
        for (i, tile) in bypass.tiles.iter_mut().enumerate() {
            tile.index = i;
        }
        snap.map.areas.insert(bypass.id.clone(), bypass);
        let plan = compute_auto_plan(&snap, PlanMode::SafeMaxProfit).unwrap();
        assert_eq!((plan.obstacles, plan.total_steps), (0, 27));
        snap.supplies.get_mut("shovel").unwrap().amount = 2;
        let plan = compute_auto_plan(&snap, PlanMode::SafeMaxProfit).unwrap();
        assert_eq!((plan.obstacles, plan.total_steps), (2, 7));
    }

    #[test]
    fn unreachable_objectives_are_not_mistaken_for_completion() {
        let mut snap = corridor();
        snap.quest_type = "plot_quest".into();
        snap.map.areas.get_mut("rm_b").unwrap().tiles[0].content = TileContent::QuestRoom;
        let hall = snap.map.areas.get_mut("cr_a").unwrap();
        hall.endpoints = None;
        hall.tiles.last_mut().unwrap().door_to = None;
        for mode in [
            PlanMode::FastestQuest,
            PlanMode::SafeMaxProfit,
            PlanMode::BountyRaid,
        ] {
            let mut partial = snap.clone();
            let plan = compute_auto_plan(&snap, mode).unwrap();
            assert!(!plan.completed && !plan.feasible);
            assert_eq!(plan.warnings.len(), 1);
            partial.map.areas.get_mut("cr_a").unwrap().tiles[3].content = TileContent::QuestRoom;
            let plan = compute_auto_plan(&partial, mode).unwrap();
            assert!(!plan.completed && plan.feasible);
            assert_eq!(plan.warnings.len(), 1);
            assert_eq!(plan.waypoints.last().unwrap().kind, WaypointKind::Quest);
        }
    }

    #[test]
    fn pickups_beyond_a_single_mask_still_compete() {
        let mut snap = corridor();
        let mut pickup = build_demo_expedition().map.areas["cr_m"].tiles[3].clone();
        pickup.door_to = None;
        let hall = snap.map.areas.get_mut("cr_a").unwrap();
        hall.tiles = vec![pickup; MASK_CAPACITY + 1];
        for (i, tile) in hall.tiles.iter_mut().enumerate() {
            tile.index = 10 * i;
        }
        let plan = compute_auto_plan(&snap, PlanMode::SafeMaxProfit).unwrap();
        assert!(plan.completed && plan.feasible);
        assert_eq!(plan.curios_collected, MASK_CAPACITY + 1);
        assert_eq!(plan.steps.last().unwrap().tile_index, 10 * MASK_CAPACITY);
    }
}
