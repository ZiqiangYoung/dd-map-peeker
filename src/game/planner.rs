use std::cmp::Reverse;
use std::collections::{BTreeSet, BinaryHeap, HashMap, HashSet, VecDeque};

use serde::{Deserialize, Serialize};

use crate::game::hunger::{HungerSimState, simulate_path_hunger};
use crate::game::localization::GameLocalization;
use crate::game::mash::encounter_matches_kill_goal;
use crate::game::model::{AreaKind, CurioInfo, ExpeditionSnapshot, Knowledge, TileContent};

mod loot;

/// Supported automatic optimal route planning modes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlanMode {
    /// Complete the quest with minimum loss, taking safe loot only along the way.
    FastestQuest,
    /// Minimize battles and unscouted traps, then maximize safe loot.
    SafeMaxProfit,
    /// Each optional battle or unscouted trap must unlock one room or two corridor pickups.
    #[serde(alias = "bounty")]
    BountyRaid,
}

impl PlanMode {
    pub fn name_zh(self) -> &'static str {
        match self {
            Self::FastestQuest => "速通撤离",
            Self::SafeMaxProfit => "潜行搜刮",
            Self::BountyRaid => "赏金攻坚",
        }
    }

    pub fn tagline_zh(self) -> &'static str {
        match self {
            Self::FastestQuest => {
                "以最小战损完成任务，优先避开战斗、未侦查陷阱与额外损耗，沿途只搜刮无副作用的祖产与金币宝石"
            }
            Self::SafeMaxProfit => {
                "不增加战斗与未侦查陷阱，只搜刮无副作用的祖产与金币宝石，优先祖产"
            }
            Self::BountyRaid => {
                "只搜刮无副作用的祖产与金币宝石（祖产优先），每多遇 1 场战斗或未侦查陷阱至少多拿 1 处房间或 2 处走廊战利品"
            }
        }
    }
}

/// A single tile-level movement step along a planned route.
#[derive(Debug, Clone, Serialize)]
pub struct PlanStep {
    pub area_id: String,
    pub tile_index: usize,
    pub mx: f32,
    pub my: f32,
    pub gx: i32,
    pub gy: i32,
    pub is_room: bool,
    /// True when retreating backwards along a corridor to return to the origin room.
    pub is_backtrack: bool,
    /// True at the deepest corridor tile where the party turns around mid-corridor.
    pub is_turnaround: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum WaypointKind {
    Quest,
    Boss,
    ExploreRoom,
    CleanseBattle,
    SecretTreasure,
    Treasure,
    Curio,
}

/// Expected quantities from loot interactions with no negative outcomes.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct LootExpectation {
    pub heirloom: f64,
    /// Gold stacks and gems, including secret room gems.
    pub wealth: f64,
}

impl LootExpectation {
    pub fn is_empty(&self) -> bool {
        self.heirloom <= 0.0 && self.wealth <= 0.0
    }

    pub fn total(&self) -> f64 {
        self.heirloom + self.wealth
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum PlannedCurioAction {
    Bare,
    Supply { supply_id: String },
}

/// An actionable stop along the planned optimal route.
#[derive(Debug, Clone, Serialize)]
pub struct PlanWaypoint {
    pub order: usize,
    pub step_index: usize,
    pub area_id: String,
    pub tile_index: usize,
    pub mx: f32,
    pub my: f32,
    pub kind: WaypointKind,
    pub title: String,
    pub detail: String,
    pub expected_loot: LootExpectation,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub planned_curio_action: Option<PlannedCurioAction>,
    pub recommended_supply: Option<String>,
    pub recommended_supply_name: Option<String>,
    /// True when claiming this waypoint requires fighting an encounter on this tile.
    pub has_battle: bool,
    /// True when the party immediately backtracks mid-corridor to the origin room after this stop.
    pub will_backtrack_after: bool,
    pub return_room_id: Option<String>,
}

/// Summary of supplies recommended/consumed along the planned route.
#[derive(Debug, Clone, Serialize)]
pub struct SupplyUsage {
    pub id: String,
    pub name_zh: String,
    pub needed: usize,
    pub in_stock: i32,
}

/// Complete automatically planned tactical route.
#[derive(Debug, Clone, Serialize)]
pub struct AutoRoutePlan {
    pub mode: PlanMode,
    pub mode_name: String,
    pub mode_tagline: String,
    pub summary: String,
    pub completed: bool,
    pub feasible: bool,
    pub start_area: String,
    pub start_tile_index: usize,
    pub steps: Vec<PlanStep>,
    pub waypoints: Vec<PlanWaypoint>,
    pub total_steps: usize,
    pub corridor_steps: usize,
    pub backtrack_steps: usize,
    pub turnaround_count: usize,
    pub rooms_entered: usize,
    pub battles: usize,
    /// Battles and unscouted traps above the quest minimum (0 for FastestQuest and SafeMaxProfit).
    pub extra_battles: usize,
    pub obstacles: usize,
    /// All distinct traps on the route, including revealed traps.
    pub traps: usize,
    pub unscouted_traps: usize,
    pub hunger_checks: usize,
    #[serde(default)]
    pub buffered_hunger_passes: usize,
    pub curios_collected: usize,
    pub expected_loot: LootExpectation,
    pub supplies_needed: Vec<SupplyUsage>,
    pub warnings: Vec<String>,
}

impl AutoRoutePlan {
    fn combat_hazards(&self) -> usize {
        self.battles + self.unscouted_traps
    }

    fn safe_sort_key(&self, rank: i32) -> (usize, Reverse<i32>, usize) {
        (self.combat_hazards(), Reverse(rank), self.total_steps)
    }
}

// ============================================================================
// Tile-Level Dungeon Graph (naturally supports mid-corridor backtracking)
// ============================================================================

#[derive(Debug, Clone)]
struct TileNode {
    area_id: String,
    tile_index: usize,
    mx: f32,
    my: f32,
    gx: i32,
    gy: i32,
    is_room: bool,
    is_secret: bool,
    knowledge: Knowledge,
    content: TileContent,
    is_boss: bool,
    curio: Option<CurioInfo>,
    profile: CurioYieldProfile,
    encounter_summary: Option<String>,
}

impl TileNode {
    fn is_unscouted_trap(&self) -> bool {
        self.content == TileContent::Trap && !self.knowledge.is_revealed()
    }

    fn is_hunger_check(&self) -> bool {
        !self.is_room && self.content == TileContent::HungerCheck
    }

    fn has_combat_hazard(&self) -> bool {
        self.content.has_battle() || self.is_unscouted_trap()
    }
}

struct TileGraph {
    nodes: Vec<TileNode>,
    adj: Vec<Vec<usize>>,
    index_of: HashMap<(String, usize), usize>,
}

impl TileGraph {
    fn from_snapshot(snap: &ExpeditionSnapshot) -> Self {
        let tables = loot::LootTables::new(snap);
        let mut nodes = Vec::new();
        let mut index_of = HashMap::new();

        for area in snap.map.areas.values() {
            let is_room = area.kind == AreaKind::Room;
            for (vec_pos, tile) in area.tiles.iter().enumerate() {
                let id = nodes.len();
                index_of.insert((area.id.clone(), vec_pos), id);
                nodes.push(TileNode {
                    area_id: area.id.clone(),
                    tile_index: vec_pos,
                    mx: tile.mx,
                    my: tile.my,
                    gx: tile.gx,
                    gy: tile.gy,
                    is_room,
                    is_secret: area.is_secret,
                    knowledge: tile.knowledge,
                    content: tile.content,
                    is_boss: tile.is_boss_battle()
                        || (tile.content.has_battle()
                            && tile.encounter.as_ref().is_some_and(|e| {
                                encounter_matches_kill_goal(&e.monster_ids, &snap.goal_ids)
                            })),
                    curio: tile.curio.clone(),
                    profile: tables.profile(tile.content, tile.curio.as_ref()),
                    encounter_summary: tile.encounter.as_ref().map(|e| e.summary.clone()),
                });
            }
        }

        let mut adj = vec![Vec::new(); nodes.len()];
        let add_edge = |adj: &mut [Vec<usize>], a: usize, b: usize| {
            if a != b {
                if !adj[a].contains(&b) {
                    adj[a].push(b);
                }
                if !adj[b].contains(&a) {
                    adj[b].push(a);
                }
            }
        };

        for area in snap.map.areas.values() {
            let len = area.tiles.len();
            if len == 0 {
                continue;
            }

            if area.kind == AreaKind::Corridor {
                for i in 0..len.saturating_sub(1) {
                    if let (Some(&u), Some(&v)) = (
                        index_of.get(&(area.id.clone(), i)),
                        index_of.get(&(area.id.clone(), i + 1)),
                    ) {
                        add_edge(&mut adj, u, v);
                    }
                }

                // Fallback endpoint room connections
                if let Some((end_a, end_b)) = &area.endpoints {
                    if let (Some(&u), Some(&v)) = (
                        index_of.get(&(area.id.clone(), 0)),
                        index_of.get(&(end_a.clone(), 0)),
                    ) {
                        add_edge(&mut adj, u, v);
                    }
                    if let (Some(&u), Some(&v)) = (
                        index_of.get(&(area.id.clone(), len - 1)),
                        index_of.get(&(end_b.clone(), 0)),
                    ) {
                        add_edge(&mut adj, u, v);
                    }
                }
            }

            // Explicit door connections (including corridor endpoints & secret room entrances)
            for (vec_pos, tile) in area.tiles.iter().enumerate() {
                if let Some(target_area) = &tile.door_to
                    && let (Some(&u), Some(&v)) = (
                        index_of.get(&(area.id.clone(), vec_pos)),
                        index_of.get(&(target_area.clone(), 0)),
                    )
                {
                    add_edge(&mut adj, u, v);
                }
            }
        }

        for list in &mut adj {
            list.sort_unstable();
        }

        Self {
            nodes,
            adj,
            index_of,
        }
    }

    fn resolve_start_node(&self, snap: &ExpeditionSnapshot) -> Option<usize> {
        if let Some(area) = snap.map.areas.get(&snap.in_area) {
            let tile_pos = area.resolve_tile_pos(snap.in_tile_index);
            if let Some(&idx) = self.index_of.get(&(snap.in_area.clone(), tile_pos)) {
                return Some(idx);
            }
        }
        if let Some(&idx) = self.index_of.get(&(snap.entrance_id.clone(), 0)) {
            return Some(idx);
        }
        (!self.nodes.is_empty()).then_some(0)
    }
}

struct DijkstraResult {
    dist: Vec<i64>,
    // State IDs are slot * node_count + node. Plain searches only have slot zero.
    prev: Vec<Option<usize>>,
    terminal: Option<Vec<usize>>,
}

impl DijkstraResult {
    fn reconstruct_path(&self, start: usize, target: usize) -> Option<Vec<usize>> {
        if self.dist[target] == i64::MAX {
            return None;
        }
        // A winning path can use a non-winning state at an intermediate tile.
        let mut state = self.terminal.as_ref().map_or(target, |best| best[target]);
        let mut path = vec![target];
        while let Some(parent) = self.prev[state] {
            state = parent;
            path.push(state % self.dist.len());
        }
        path.reverse();
        (path[0] == start).then_some(path)
    }
}

/// Intermediate legs have no known arrival buffer. Estimate each check at full
/// cost here and simulate the actual sequence when scoring the stitched path.
fn run_dijkstra<F>(graph: &TileGraph, start: usize, edge_cost: F) -> DijkstraResult
where
    F: Fn(usize, bool) -> Option<i64>,
{
    let (dist, prev) = search_states(graph, start, 1, 0, |_, next, _| {
        let cost = edge_cost(next, graph.nodes[next].is_hunger_check())?;
        Some((0, cost))
    });
    DijkstraResult {
        dist,
        prev,
        terminal: None,
    }
}

/// For the first leg, encode each buffer value (0..=2) with one bit recording
/// whether we have entered a different room since leaving the initial room.
fn run_dijkstra_hunger_aware<F>(
    snap: &ExpeditionSnapshot,
    graph: &TileGraph,
    start: usize,
    edge_cost: F,
) -> DijkstraResult
where
    F: Fn(usize, bool) -> Option<i64>,
{
    const SLOTS: usize = 3 * 2;
    let initial = HungerSimState::from_snapshot(snap);
    let start_slot = initial.buffer.clamp(0, 2) as usize * 2;
    let (costs, prev) = search_states(graph, start, SLOTS, start_slot, |node, next, slot| {
        let u = &graph.nodes[node];
        let v = &graph.nodes[next];
        let mut buffer = slot / 2;
        let mut exited = slot % 2 != 0;
        if v.is_room
            && v.area_id != u.area_id
            && (exited || initial.last_room.as_deref() != Some(v.area_id.as_str()))
        {
            buffer = buffer.saturating_sub(1);
            exited = true;
        }
        let triggered = v.is_hunger_check() && buffer == 0;
        if triggered {
            buffer = 2;
        }
        let cost = edge_cost(next, triggered)?;
        Some((buffer * 2 + usize::from(exited), cost))
    });

    let n = graph.nodes.len();
    let mut dist = costs[..n].to_vec();
    let mut terminal: Vec<_> = (0..n).collect();
    for (state, &cost) in costs.iter().enumerate().skip(n) {
        let node = state % n;
        if cost < dist[node] {
            dist[node] = cost;
            terminal[node] = state;
        }
    }
    DijkstraResult {
        dist,
        prev,
        terminal: Some(terminal),
    }
}

/// The transition returns the destination slot and edge cost, or None for a blocked edge.
fn search_states<F>(
    graph: &TileGraph,
    start: usize,
    slots: usize,
    start_slot: usize,
    transition: F,
) -> (Vec<i64>, Vec<Option<usize>>)
where
    F: Fn(usize, usize, usize) -> Option<(usize, i64)>,
{
    let n = graph.nodes.len();
    let mut dist = vec![i64::MAX; n * slots];
    let mut prev = vec![None; n * slots];
    let mut heap = BinaryHeap::new();

    let start_state = start_slot * n + start;
    dist[start_state] = 0;
    heap.push((Reverse(0_i64), start_state));

    while let Some((Reverse(cost), state)) = heap.pop() {
        if cost > dist[state] {
            continue;
        }
        let node = state % n;
        for &next in &graph.adj[node] {
            let Some((slot, step_cost)) = transition(node, next, state / n) else {
                continue;
            };
            let next_state = slot * n + next;
            let next_cost = cost.saturating_add(step_cost);
            if next_cost < dist[next_state] {
                dist[next_state] = next_cost;
                prev[next_state] = Some(state);
                heap.push((Reverse(next_cost), next_state));
            }
        }
    }
    (dist, prev)
}

// ============================================================================
// Public Entry Point
// ============================================================================

/// Compute an automatically optimized tactical route for the given mode using fallback localization.
pub fn compute_auto_plan(snap: &ExpeditionSnapshot, mode: PlanMode) -> Option<AutoRoutePlan> {
    let loc = GameLocalization::fallback_only();
    compute_auto_plan_with_loc(snap, mode, &loc)
}

/// Compute an automatically optimized tactical route for the given mode using `loc`.
pub fn compute_auto_plan_with_loc(
    snap: &ExpeditionSnapshot,
    mode: PlanMode,
    loc: &GameLocalization,
) -> Option<AutoRoutePlan> {
    let graph = TileGraph::from_snapshot(snap);
    let start_node = graph.resolve_start_node(snap)?;

    match mode {
        PlanMode::FastestQuest => Some(plan_fastest_quest(snap, &graph, start_node, loc)),
        PlanMode::SafeMaxProfit => Some(plan_safe_max_profit(snap, &graph, start_node, loc)),
        PlanMode::BountyRaid => Some(plan_bounty_raid(snap, &graph, start_node, loc)),
    }
}

// ============================================================================
// Mode 1: Minimum-Loss Quest Completion & Return
// ============================================================================

#[derive(Debug, Clone)]
struct TargetSpec {
    node: usize,
    kind: WaypointKind,
    title: String,
    detail: String,
    expected_loot: LootUnits,
    routing_weight: i32,
    recommended_supply: Option<String>,
    recommended_supply_name: Option<String>,
}

impl TargetSpec {
    fn loot(
        node: usize,
        tile: &TileNode,
        outcome: CurioOutcome,
        supply: Option<&str>,
        loc: &GameLocalization,
    ) -> Self {
        let kind = if tile.content == TileContent::SecretTreasure || tile.is_secret {
            WaypointKind::SecretTreasure
        } else if tile.profile.is_treasure {
            WaypointKind::Treasure
        } else {
            WaypointKind::Curio
        };
        let title = tile
            .curio
            .as_ref()
            .map(|c| c.name.clone())
            .unwrap_or_else(|| tile.content.label_zh().into());
        let recommended_supply_name = supply.map(|s| loc.supply_name(s));
        let detail = match &recommended_supply_name {
            Some(name) => format!("用{name}"),
            None => "徒手".into(),
        };
        Self {
            node,
            kind,
            title,
            detail,
            expected_loot: outcome.loot,
            routing_weight: outcome.routing_weight(),
            recommended_supply: supply.map(str::to_owned),
            recommended_supply_name,
        }
    }
}

/// Field order is the strict loss priority. Score whole routes so cleared tiles
/// count once and only checks that actually trigger draw from the food stock.
#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
struct FastestLossKey {
    combat_hazards: usize,
    uncovered: usize,
    missing_shovels: usize,
    covered: usize,
    travel: usize,
    total_steps: usize,
}

impl FastestLossKey {
    fn new(plan: &AutoRoutePlan, shovels: usize, meals: usize) -> Self {
        let missing_shovels = plan.obstacles.saturating_sub(shovels);
        Self {
            combat_hazards: plan.combat_hazards(),
            uncovered: missing_shovels + plan.hunger_checks.saturating_sub(meals),
            missing_shovels,
            covered: plan.obstacles.min(shovels) + plan.hunger_checks.min(meals),
            travel: plan.total_steps * 10 + plan.backtrack_steps * 2,
            total_steps: plan.total_steps,
        }
    }
}

// Estimates for generating candidates, with one unit per step. Leave room for
// thousands of hazard crossings below the subset DP's i64::MAX / 4 sentinel.
const FASTEST_COMBAT: i64 = 100_000_000_000_000;
const FASTEST_UNCOVERED: i64 = 100_000_000_000;
const FASTEST_HAND_DIG: i64 = FASTEST_UNCOVERED + 100_000_000;
const FASTEST_COVERED: i64 = 100_000;

#[derive(Clone, Copy)]
struct FastestCosts {
    obstacle: i64,
    hunger: i64,
}

fn plan_fastest_quest(
    snap: &ExpeditionSnapshot,
    graph: &TileGraph,
    start_node: usize,
    loc: &GameLocalization,
) -> AutoRoutePlan {
    let (targets, required_count, quest_desc) = identify_quest_targets(snap, graph, loc);

    if required_count == 0 {
        return empty_plan(
            PlanMode::FastestQuest,
            graph,
            start_node,
            true,
            true,
            format!("{quest_desc}：已完成"),
            Vec::new(),
        );
    }

    // Phase 1: seed the search with SafeMaxProfit's hazard sets, then add
    // quest-only routes that price supplies ahead of distance.
    let total_targets = targets.len();
    let (mut hazard_sets, candidates) =
        compute_min_mandatory_hazards(snap, graph, start_node, targets, required_count);
    let mut warnings = Vec::new();
    if candidates.len() < total_targets {
        warnings.push("部分任务目标在当前地图拓扑中无法连通，已仅规划可达目标。".into());
    }

    let effective_required = required_count.min(candidates.len());
    if effective_required == 0 {
        return empty_plan(
            PlanMode::FastestQuest,
            graph,
            start_node,
            false,
            false,
            "无法找到通往剩余任务目标的可行路径。".into(),
            warnings,
        );
    }

    let shovels = snap.supply_count("shovel").max(0) as usize;
    let meals = snap.supply_count("food").max(0) as usize / 4;
    let costs = FastestCosts {
        obstacle: if shovels > 0 {
            FASTEST_COVERED
        } else {
            FASTEST_HAND_DIG
        },
        hunger: if meals > 0 {
            FASTEST_COVERED
        } else {
            FASTEST_UNCOVERED
        },
    };
    let paths = |allowed, prices| {
        fastest_quest_paths(
            snap,
            graph,
            start_node,
            &candidates,
            effective_required,
            allowed,
            prices,
        )
    };
    for path in paths(None, costs) {
        hazard_sets.push(collect_unique_hazards(&path, start_node, graph));
    }
    let hazard_sets = prune_fastest_hazards(
        graph,
        start_node,
        &candidates,
        effective_required,
        hazard_sets,
    );
    let min_hazards = hazard_sets.first().map_or(0, BTreeSet::len);

    // Phase 2: lock each minimum set. Loot allocation only sees the resulting
    // quest path and never contributes to route selection.
    let quest_map: HashMap<_, _> = candidates.iter().map(|t| (t.node, t.clone())).collect();
    let loss = |plan: &AutoRoutePlan| FastestLossKey::new(plan, shovels, meals);
    let mut best_plan = None;
    for allowed in &hazard_sets {
        let solve = |prices| {
            paths(Some(allowed), prices)
                .into_iter()
                .map(|path| {
                    build_auto_plan_from_path(
                        snap,
                        graph,
                        PlanMode::FastestQuest,
                        &path,
                        &quest_map,
                        &quest_desc,
                        warnings.clone(),
                        loc,
                    )
                    .0
                })
                .min_by_key(loss)
        };
        let Some(mut best) = solve(costs) else {
            continue;
        };

        // A leg cannot know what earlier legs spent. Retry once per depleted
        // supply at its uncovered cost, retaining the exact whole-route winner.
        if shovels > 0
            && best.obstacles > shovels
            && let Some(alt) = solve(FastestCosts {
                obstacle: FASTEST_HAND_DIG,
                ..costs
            })
            && loss(&alt) < loss(&best)
        {
            best = alt;
        }
        if meals > 0
            && best.hunger_checks > meals
            && let Some(alt) = solve(FastestCosts {
                hunger: FASTEST_UNCOVERED,
                ..costs
            })
            && loss(&alt) < loss(&best)
        {
            best = alt;
        }
        if best_plan
            .as_ref()
            .is_none_or(|plan| loss(&best) < loss(plan))
        {
            best_plan = Some(best);
        }
    }

    if let Some(mut plan) = best_plan {
        plan.extra_battles = plan.combat_hazards().saturating_sub(min_hazards);
        return plan;
    }
    empty_plan(
        PlanMode::FastestQuest,
        graph,
        start_node,
        false,
        false,
        "未能生成任务路线。".into(),
        warnings,
    )
}

/// A repeatedly crossed hub can make a second hazard look cheaper than
/// returning through the hub. Try every feasible removal, including ties.
fn prune_fastest_hazards(
    graph: &TileGraph,
    start_node: usize,
    targets: &[TargetSpec],
    required: usize,
    mut pending: Vec<BTreeSet<usize>>,
) -> Vec<BTreeSet<usize>> {
    let mut seen = HashSet::new();
    let mut minimum = usize::MAX;
    let mut result = Vec::new();
    while let Some(allowed) = pending.pop() {
        if !seen.insert(allowed.clone()) {
            continue;
        }
        let blocked: Vec<_> = graph
            .nodes
            .iter()
            .enumerate()
            .map(|(v, node)| v != start_node && node.has_combat_hazard() && !allowed.contains(&v))
            .collect();
        let reached = bounty_reachable(graph, start_node, &blocked);
        if targets.iter().filter(|t| reached[t.node]).count() < required {
            continue;
        }
        if allowed.is_empty() {
            return vec![allowed];
        }
        for h in &allowed {
            let mut subset = allowed.clone();
            subset.remove(h);
            pending.push(subset);
        }
        if allowed.len() < minimum {
            minimum = allowed.len();
            result.clear();
        }
        if allowed.len() == minimum {
            result.push(allowed);
        }
    }
    result
}

fn fastest_quest_paths(
    snap: &ExpeditionSnapshot,
    graph: &TileGraph,
    start_node: usize,
    targets: &[TargetSpec],
    required: usize,
    allowed_hazards: Option<&BTreeSet<usize>>,
    costs: FastestCosts,
) -> Vec<Vec<usize>> {
    let edge_cost = |v: usize, triggered: bool| {
        let node = &graph.nodes[v];
        let mut cost = 1;
        if v != start_node && node.has_combat_hazard() {
            match allowed_hazards {
                // Exploration may skip a target, so even target rooms pay here.
                None => cost += FASTEST_COMBAT,
                Some(allowed) if !allowed.contains(&v) => return None,
                Some(_) => {} // Already budgeted once, even when crossed again.
            }
        }
        if v != start_node && node.content == TileContent::Obstacle {
            cost += costs.obstacle;
        }
        if triggered {
            cost += costs.hunger;
        }
        Some(cost)
    };
    let start_dijk = run_dijkstra_hunger_aware(snap, graph, start_node, edge_cost);
    let points: Vec<_> = std::iter::once(start_node)
        .chain(
            targets
                .iter()
                .map(|t| t.node)
                .filter(|&v| start_dijk.dist[v] < i64::MAX),
        )
        .collect();
    let m = points.len() - 1;
    if m < required {
        return Vec::new();
    }
    let dijks: Vec<_> = std::iter::once(start_dijk)
        .chain(
            points[1..]
                .iter()
                .map(|&v| run_dijkstra(graph, v, edge_cost)),
        )
        .collect();
    let (dist, cover) = build_pairwise_tables(&points, &dijks);
    let orders = if m <= 15 {
        solve_exact_subset_tsp(m, required, &dist, &cover)
    } else {
        vec![solve_heuristic_subset_tsp(
            m, required, &dist, &dijks, &points,
        )]
    };
    orders
        .iter()
        .map(|order| stitch_node_path(start_node, order, &points, &dijks))
        .collect()
}

fn identify_quest_targets(
    snap: &ExpeditionSnapshot,
    graph: &TileGraph,
    loc: &GameLocalization,
) -> (Vec<TargetSpec>, usize, String) {
    let mut targets = Vec::new();

    match snap.quest_type.as_str() {
        qt if qt == "kill_boss" || qt.starts_with("kill_") => {
            for (idx, n) in graph.nodes.iter().enumerate() {
                if n.is_boss {
                    let detail = n
                        .encounter_summary
                        .clone()
                        .unwrap_or_else(|| "Boss 战".into());
                    targets.push(TargetSpec {
                        node: idx,
                        kind: WaypointKind::Boss,
                        title: format!("Boss · {}", area_short_label(snap, &n.area_id)),
                        detail,
                        expected_loot: LootUnits::ZERO,
                        routing_weight: 0,
                        recommended_supply: None,
                        recommended_supply_name: None,
                    });
                }
            }
            let req = targets.len();
            (targets, req, "击杀 Boss".into())
        }
        "cleanse" => {
            for (idx, n) in graph.nodes.iter().enumerate() {
                if n.is_room && !n.is_secret && n.content.has_battle() {
                    let detail = n
                        .encounter_summary
                        .clone()
                        .unwrap_or_else(|| n.content.label_zh().into());
                    targets.push(TargetSpec {
                        node: idx,
                        kind: WaypointKind::CleanseBattle,
                        title: format!("清剿 · {}", area_short_label(snap, &n.area_id)),
                        detail,
                        expected_loot: LootUnits::ZERO,
                        routing_weight: 0,
                        recommended_supply: None,
                        recommended_supply_name: None,
                    });
                }
            }
            let req = targets.len();
            (targets, req, format!("清理 {} 处房间战斗", req))
        }
        "gather" | "activate" => {
            for (idx, n) in graph.nodes.iter().enumerate() {
                let is_q =
                    n.content.is_quest_content() || n.curio.as_ref().is_some_and(|c| c.is_quest);
                if is_q {
                    let title = n
                        .curio
                        .as_ref()
                        .map(|c| c.name.clone())
                        .unwrap_or_else(|| "任务目标".into());
                    let rec_sup = n
                        .curio
                        .as_ref()
                        .and_then(|c| c.quest_supply.clone());
                    let rec_sup_name = rec_sup.as_deref().map(|s| loc.supply_name(s));
                    let detail = if let Some(ref sname) = rec_sup_name {
                        format!("用{sname}")
                    } else if snap.quest_type == "activate" {
                        "激活".into()
                    } else {
                        "拾取".into()
                    };
                    targets.push(TargetSpec {
                        node: idx,
                        kind: WaypointKind::Quest,
                        title,
                        detail,
                        expected_loot: LootUnits::ZERO,
                        routing_weight: 0,
                        recommended_supply: rec_sup,
                        recommended_supply_name: rec_sup_name,
                    });
                }
            }
            let req = targets.len();
            let desc = if snap.quest_type == "activate" {
                format!("激活 {} 处任务奇物", req)
            } else {
                format!("收集 {} 处任务物品", req)
            };
            (targets, req, desc)
        }
        "explore" => {
            let mut total_rooms = 0usize;
            let mut visited_rooms = 0usize;
            for (idx, n) in graph.nodes.iter().enumerate() {
                if n.is_room && !n.is_secret {
                    total_rooms += 1;
                    let already_visited =
                        n.knowledge == Knowledge::Visited || n.area_id == snap.in_area;
                    if already_visited {
                        visited_rooms += 1;
                    } else {
                        targets.push(TargetSpec {
                            node: idx,
                            kind: WaypointKind::ExploreRoom,
                            title: format!("探索 {}", area_short_label(snap, &n.area_id)),
                            detail: n.content.label_zh().into(),
                            expected_loot: LootUnits::ZERO,
                            routing_weight: 0,
                            recommended_supply: None,
                            recommended_supply_name: None,
                        });
                    }
                }
            }
            // Darkest Dungeon 90% exploration threshold: ceil(0.9 * total_rooms)
            let required_total = (total_rooms * 9).div_ceil(10);
            let needed = required_total.saturating_sub(visited_rooms);
            let desc = format!("探索 90% 房间 ({visited_rooms}/{total_rooms})");
            (targets, needed, desc)
        }
        _ => {
            // Generic / plot_quest fallback: prefer Boss -> Quest targets -> Room battles -> 90% rooms
            for (idx, n) in graph.nodes.iter().enumerate() {
                if n.is_boss {
                    let detail = n
                        .encounter_summary
                        .clone()
                        .unwrap_or_else(|| "剧情 Boss".into());
                    targets.push(TargetSpec {
                        node: idx,
                        kind: WaypointKind::Boss,
                        title: format!("Boss · {}", area_short_label(snap, &n.area_id)),
                        detail,
                        expected_loot: LootUnits::ZERO,
                        routing_weight: 0,
                        recommended_supply: None,
                        recommended_supply_name: None,
                    });
                }
            }
            if !targets.is_empty() {
                let req = targets.len();
                return (targets, req, snap.quest_type_name.clone());
            }

            for (idx, n) in graph.nodes.iter().enumerate() {
                if n.content.is_quest_content() || n.curio.as_ref().is_some_and(|c| c.is_quest) {
                    let rec_sup = n
                        .curio
                        .as_ref()
                        .and_then(|c| c.quest_supply.clone());
                    let rec_sup_name = rec_sup.as_deref().map(|s| loc.supply_name(s));
                    let detail = rec_sup_name
                        .as_ref()
                        .map(|sname| format!("用{sname}"))
                        .unwrap_or_else(|| n.content.label_zh().into());
                    targets.push(TargetSpec {
                        node: idx,
                        kind: WaypointKind::Quest,
                        title: n
                            .curio
                            .as_ref()
                            .map(|c| c.name.clone())
                            .unwrap_or_else(|| "任务目标".into()),
                        detail,
                        expected_loot: LootUnits::ZERO,
                        routing_weight: 0,
                        recommended_supply: rec_sup,
                        recommended_supply_name: rec_sup_name,
                    });
                }
            }
            if !targets.is_empty() {
                let req = targets.len();
                return (targets, req, snap.quest_type_name.clone());
            }

            // Fallback to 90% exploration
            let mut total_rooms = 0usize;
            let mut visited_rooms = 0usize;
            for (idx, n) in graph.nodes.iter().enumerate() {
                if n.is_room && !n.is_secret {
                    total_rooms += 1;
                    if n.knowledge == Knowledge::Visited || n.area_id == snap.in_area {
                        visited_rooms += 1;
                    } else {
                        targets.push(TargetSpec {
                            node: idx,
                            kind: WaypointKind::ExploreRoom,
                            title: format!("探索 {}", area_short_label(snap, &n.area_id)),
                            detail: n.content.label_zh().into(),
                            expected_loot: LootUnits::ZERO,
                            routing_weight: 0,
                            recommended_supply: None,
                            recommended_supply_name: None,
                        });
                    }
                }
            }
            let required_total = (total_rooms * 9).div_ceil(10);
            let needed = required_total.saturating_sub(visited_rooms);
            (targets, needed, snap.quest_type_name.clone())
        }
    }
}

/// Exact Held-Karp bitmask DP for visiting at least `required` out of `m` targets (m <= 15).
/// Returns top candidate target visit orders (indices into `candidates`, 0..m).
fn solve_exact_subset_tsp(
    m: usize,
    required: usize,
    pair_dist: &[Vec<i64>],
    cover_mask: &[Vec<u32>],
) -> Vec<Vec<usize>> {
    let num_masks = 1usize << m;
    let inf = i64::MAX / 4;
    let mut dp = vec![vec![inf; m]; num_masks];
    let mut parent: Vec<Vec<Option<(usize, usize)>>> = vec![vec![None; m]; num_masks];

    for j in 0..m {
        let d = pair_dist[0][j + 1];
        if d < inf {
            let mask = (cover_mask[0][j + 1] as usize) | (1 << j);
            if d < dp[mask][j] {
                dp[mask][j] = d;
                parent[mask][j] = Some((0, usize::MAX));
            }
        }
    }

    for mask in 1..num_masks {
        for last in 0..m {
            let cur_cost = dp[mask][last];
            if cur_cost >= inf {
                continue;
            }
            for next in 0..m {
                if (mask & (1 << next)) != 0 {
                    continue;
                }
                let step = pair_dist[last + 1][next + 1];
                if step >= inf {
                    continue;
                }
                let next_mask = mask | (cover_mask[last + 1][next + 1] as usize) | (1 << next);
                let cand = cur_cost + step;
                if cand < dp[next_mask][next] {
                    dp[next_mask][next] = cand;
                    parent[next_mask][next] = Some((mask, last));
                }
            }
        }
    }

    // Collect top terminal states satisfying `mask.count_ones() >= required`
    let mut finals: Vec<(i64, usize, usize)> = Vec::new();
    for (mask, row) in dp.iter().enumerate().skip(1) {
        if (mask.count_ones() as usize) < required {
            continue;
        }
        for (last, &c) in row.iter().enumerate() {
            if c < inf {
                finals.push((c, mask, last));
            }
        }
    }
    finals.sort_by_key(|&(c, _, _)| c);
    finals.truncate(16);

    let mut orders = Vec::new();
    let mut seen = HashSet::new();
    for (_, mut mask, mut last) in finals {
        let mut seq = Vec::new();
        while let Some((prev_mask, prev_last)) = parent[mask][last] {
            seq.push(last);
            if prev_last == usize::MAX {
                break;
            }
            mask = prev_mask;
            last = prev_last;
        }
        seq.reverse();
        if seen.insert(seq.clone()) {
            orders.push(seq);
        }
    }
    orders
}

/// Fast greedy + 2-opt + swap local search fallback when `m > 15` (e.g., giant Crimson Court maps).
fn solve_heuristic_subset_tsp(
    m: usize,
    required: usize,
    pair_dist: &[Vec<i64>],
    dijks: &[DijkstraResult],
    point_nodes: &[usize],
) -> Vec<usize> {
    let mut visited = vec![false; m];
    let mut visited_count = 0usize;
    let mut order = Vec::new();
    let mut cur_pt = 0usize; // 0 = start

    let node_to_idx: HashMap<usize, usize> = point_nodes
        .iter()
        .enumerate()
        .skip(1)
        .map(|(pi, &nid)| (nid, pi - 1))
        .collect();

    while visited_count < required {
        let mut best_next = None;
        let mut best_cost = i64::MAX;
        for j in 0..m {
            if visited[j] {
                continue;
            }
            let d = pair_dist[cur_pt][j + 1];
            if d < best_cost {
                best_cost = d;
                best_next = Some(j);
            }
        }
        let Some(next) = best_next else { break };
        if let Some(path) = dijks[cur_pt].reconstruct_path(point_nodes[cur_pt], point_nodes[next + 1])
        {
            for &nid in &path {
                if let Some(&ti) = node_to_idx.get(&nid)
                    && !visited[ti]
                {
                    visited[ti] = true;
                    visited_count += 1;
                }
            }
        }
        if !visited[next] {
            visited[next] = true;
            visited_count += 1;
        }
        order.push(next);
        cur_pt = next + 1;
    }

    // 2-opt improvement on the chosen sequence
    two_opt_improve(&mut order, pair_dist);
    order
}

fn two_opt_improve(order: &mut [usize], pair_dist: &[Vec<i64>]) {
    let n = order.len();
    if n < 3 {
        return;
    }
    let route_cost = |seq: &[usize]| -> i64 {
        let mut total = pair_dist[0][seq[0] + 1];
        for w in seq.windows(2) {
            total = total.saturating_add(pair_dist[w[0] + 1][w[1] + 1]);
        }
        total
    };

    let mut improved = true;
    while improved {
        improved = false;
        let base = route_cost(order);
        'outer: for i in 0..n - 1 {
            for j in i + 1..n {
                order[i..=j].reverse();
                if route_cost(order) < base {
                    improved = true;
                    break 'outer;
                }
                order[i..=j].reverse();
            }
        }
    }
}

// ============================================================================
// Expected loot and exact supply allocation
// ============================================================================

/// Keep sub-cent precision until display. Field order defines the lexicographic
/// allocation priority: no amount of wealth outweighs a gain in heirlooms.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord)]
struct LootUnits {
    heirloom: i64,
    wealth: i64,
}

impl LootUnits {
    const SCALE: i64 = 1_000_000;
    const ZERO: Self = Self {
        heirloom: 0,
        wealth: 0,
    };

    fn is_zero(self) -> bool {
        self == Self::ZERO
    }

    fn neg(self) -> Self {
        Self {
            heirloom: -self.heirloom,
            wealth: -self.wealth,
        }
    }

    fn add(self, rhs: Self) -> Self {
        Self {
            heirloom: self.heirloom + rhs.heirloom,
            wealth: self.wealth + rhs.wealth,
        }
    }

    fn hundredths(value: i64) -> i64 {
        (value * 100 + Self::SCALE / 2) / Self::SCALE
    }

    fn to_expectation(self) -> LootExpectation {
        let count = |v| Self::hundredths(v) as f64 / 100.0;
        LootExpectation {
            heirloom: count(self.heirloom),
            wealth: count(self.wealth),
        }
    }

    fn format_hundredths(v: i64) -> String {
        if v % 100 == 0 {
            format!("{}", v / 100)
        } else if v % 10 == 0 {
            format!("{}.{}", v / 100, (v % 100) / 10)
        } else {
            format!("{}.{:02}", v / 100, v % 100)
        }
    }

    fn summary_parts(self) -> Vec<String> {
        let mut parts = Vec::new();
        for (label, val) in [("祖产", self.heirloom), ("金币宝石", self.wealth)] {
            let val = Self::hundredths(val);
            if val > 0 {
                parts.push(format!("{label} {}", Self::format_hundredths(val)));
            }
        }
        parts
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct CurioOutcome {
    loot: LootUnits,
    /// True for unlocking a Secret Room Ancient Artifact (`secret_stash`) with `skeleton_key`.
    is_secret_key: bool,
}

impl CurioOutcome {
    const NONE: Self = Self {
        loot: LootUnits::ZERO,
        is_secret_key: false,
    };

    const fn items(loot: LootUnits) -> Self {
        Self {
            loot,
            is_secret_key: false,
        }
    }

    const fn secret_key_items(loot: LootUnits) -> Self {
        Self {
            loot,
            is_secret_key: true,
        }
    }

    fn is_actionable(self) -> bool {
        !self.loot.is_zero()
    }

    /// Internal pathfinding attraction weight used solely to trade off optional detours against
    /// tile distance and corridor hazards (never exposed as monetary profit).
    fn routing_weight(self) -> i32 {
        // A finite 10:1 heirloom-to-wealth ratio lets hazards and distance still
        // rule out costly detours. Secret keys only break allocation ties.
        ((1000 * self.loot.heirloom + 100 * self.loot.wealth) / LootUnits::SCALE) as i32
    }
}

#[derive(Debug, Clone, Copy)]
struct CurioYieldProfile {
    bare: CurioOutcome,
    rec: Option<(&'static str, CurioOutcome)>,
    alt: Option<(&'static str, CurioOutcome)>,
    is_treasure: bool,
}

impl CurioYieldProfile {
    const EMPTY: Self = Self {
        bare: CurioOutcome::NONE,
        rec: None,
        alt: None,
        is_treasure: false,
    };

    fn has_any_action(&self) -> bool {
        self.bare.is_actionable()
            || self.rec.is_some_and(|(_, o)| o.is_actionable())
            || self.alt.is_some_and(|(_, o)| o.is_actionable())
    }

    fn outcome_for(&self, supply: Option<&str>) -> CurioOutcome {
        if let Some(s) = supply {
            if let Some((rec_id, out)) = self.rec
                && rec_id == s
            {
                return out;
            }
            if let Some((alt_id, out)) = self.alt
                && alt_id == s
            {
                return out;
            }
        }
        self.bare
    }

    fn best_interaction(
        &self,
        stock: impl Fn(&str) -> i32,
    ) -> (CurioOutcome, Option<&'static str>) {
        let mut best = (self.bare, None);
        for (id, out) in [self.rec, self.alt].into_iter().flatten() {
            if stock(id) > 0 && out.score() > best.0.score() {
                best = (out, Some(id));
            }
        }
        best
    }
}

// Derived ordering also ranks marginal gains on residual edges. Coverage
// counts safe stops for FastestQuest or required loot units for BountyRaid.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord)]
struct RewardScore {
    coverage: i64,
    loot: LootUnits,
    secret_key: i64,
    tie_break: i64,
}

impl CurioOutcome {
    fn score(self) -> RewardScore {
        RewardScore {
            loot: self.loot,
            secret_key: i64::from(self.is_secret_key),
            ..RewardScore::ZERO
        }
    }
}

impl RewardScore {
    const ZERO: Self = Self {
        coverage: 0,
        loot: LootUnits::ZERO,
        secret_key: 0,
        tie_break: 0,
    };

    fn has_positive_gain(self) -> bool {
        Self {
            tie_break: 0,
            ..self
        } > Self::ZERO
    }

    fn add(self, rhs: Self) -> Self {
        Self {
            coverage: self.coverage + rhs.coverage,
            loot: self.loot.add(rhs.loot),
            secret_key: self.secret_key + rhs.secret_key,
            tie_break: self.tie_break + rhs.tie_break,
        }
    }

    fn neg(self) -> Self {
        Self {
            coverage: -self.coverage,
            loot: self.loot.neg(),
            secret_key: -self.secret_key,
            tie_break: -self.tie_break,
        }
    }
}

struct SupplyDpItem {
    node: usize,
    prof: CurioYieldProfile,
    coverage_weight: i64,
}

#[derive(Clone)]
struct ResidualEdge {
    to: usize,
    rev: usize,
    rem_cap: i32,
    weight: RewardScore,
    supply_id: Option<&'static str>,
}

/// Maximum-gain matching over the item-to-supply network. Compare each
/// interaction against the bare outcome, including any loot it would forfeit.
fn solve_supply_allocation_dp(
    items: &[SupplyDpItem],
    available_supplies: &HashMap<String, i32>,
) -> Vec<Option<&'static str>> {
    let k = items.len();
    if k == 0 {
        return Vec::new();
    }

    let mut supply_ids: Vec<&'static str> = Vec::new();
    let mut supply_idx_of: HashMap<&'static str, usize> = HashMap::new();
    for item in items {
        for (sup_id, _) in [item.prof.rec, item.prof.alt].into_iter().flatten() {
            if !supply_idx_of.contains_key(sup_id) {
                let idx = supply_ids.len();
                supply_ids.push(sup_id);
                supply_idx_of.insert(sup_id, idx);
            }
        }
    }
    if supply_ids.is_empty() {
        return vec![None; k];
    }

    let s_cnt = supply_ids.len();
    let src = 0usize;
    let item_base = 1usize;
    let sup_base = 1 + k;
    let sink = 1 + k + s_cnt;
    let num_v = sink + 1;

    let mut adj: Vec<Vec<ResidualEdge>> = vec![Vec::new(); num_v];
    let add_edge = |adj: &mut [Vec<ResidualEdge>],
                    u: usize,
                    v: usize,
                    cap: i32,
                    weight: RewardScore,
                    supply_id: Option<&'static str>| {
        let u_rev = adj[v].len();
        let v_rev = adj[u].len();
        adj[u].push(ResidualEdge {
            to: v,
            rev: u_rev,
            rem_cap: cap,
            weight,
            supply_id,
        });
        adj[v].push(ResidualEdge {
            to: u,
            rev: v_rev,
            rem_cap: 0,
            weight: weight.neg(),
            supply_id: None,
        });
    };

    for (i, item) in items.iter().enumerate() {
        add_edge(&mut adj, src, item_base + i, 1, RewardScore::ZERO, None);

        let base = item.prof.bare;
        let mut added_sup: Option<&'static str> = None;
        for (is_rec, opt) in [(true, item.prof.rec), (false, item.prof.alt)] {
            let Some((sup_id, out)) = opt else {
                continue;
            };
            if added_sup == Some(sup_id) {
                continue;
            }
            added_sup = Some(sup_id);

            // An upgrade to a safe bare interaction adds loot but no new stop.
            let extra_stop = i64::from(out.is_actionable()) - i64::from(base.is_actionable());
            let delta = RewardScore {
                coverage: item.coverage_weight * extra_stop,
                tie_break: ((k - i) * 2 + usize::from(is_rec)) as i64,
                ..out.score().add(base.score().neg())
            };
            if delta.has_positive_gain() {
                let s_idx = supply_idx_of[sup_id];
                add_edge(
                    &mut adj,
                    item_base + i,
                    sup_base + s_idx,
                    1,
                    delta,
                    Some(sup_id),
                );
            }
        }
    }

    for (s_idx, &sup_id) in supply_ids.iter().enumerate() {
        let stock = available_supplies.get(sup_id).copied().unwrap_or(0).max(0);
        if stock > 0 {
            add_edge(
                &mut adj,
                sup_base + s_idx,
                sink,
                stock,
                RewardScore::ZERO,
                None,
            );
        }
    }

    // Successive maximum-gain augmenting paths via Bellman-Ford DP
    for _ in 0..k {
        let mut best: Vec<Option<RewardScore>> = vec![None; num_v];
        let mut prev: Vec<Option<(usize, usize)>> = vec![None; num_v];
        best[src] = Some(RewardScore::ZERO);

        for _round in 0..num_v.saturating_sub(1) {
            let mut changed = false;
            for u in 0..num_v {
                let Some(cur_score) = best[u] else {
                    continue;
                };
                for (ei, edge) in adj[u].iter().enumerate() {
                    if edge.rem_cap <= 0 {
                        continue;
                    }
                    let cand = cur_score.add(edge.weight);
                    if best[edge.to].is_none_or(|b| cand > b) {
                        best[edge.to] = Some(cand);
                        prev[edge.to] = Some((u, ei));
                        changed = true;
                    }
                }
            }
            if !changed {
                break;
            }
        }

        let Some(sink_gain) = best[sink] else {
            break;
        };
        if !sink_gain.has_positive_gain() {
            break;
        }

        let mut cur = sink;
        while let Some((u, ei)) = prev[cur] {
            let rev = adj[u][ei].rev;
            adj[u][ei].rem_cap -= 1;
            adj[cur][rev].rem_cap += 1;
            cur = u;
        }
    }

    let mut assigned = vec![None; k];
    for i in 0..k {
        for edge in &adj[item_base + i] {
            if let Some(sup_id) = edge.supply_id
                && edge.rem_cap == 0
            {
                assigned[i] = Some(sup_id);
                break;
            }
        }
    }
    assigned
}

fn supply_display_order(id: &str) -> usize {
    match id {
        "skeleton_key" => 0,
        "shovel" => 1,
        "holy_water" => 2,
        "medicinal_herbs" => 3,
        "antivenom" => 4,
        "bandage" => 5,
        "torch" => 6,
        "the_blood" => 7,
        "dog_treats" => 8,
        "laudanum" => 9,
        "the_cure" => 10,
        "aegis_scale" | "snake_scale" => 11,
        "firewood" => 12,
        "food" => 13,
        _ => 99,
    }
}

struct PathInteractionAllocation {
    waypoint_specs: Vec<TargetSpec>,
    expected_units: LootUnits,
    total_routing_weight: i32,
    has_unassigned_stops: bool,
    supplies_needed: Vec<SupplyUsage>,
    chosen_by_node: HashMap<usize, (CurioOutcome, Option<&'static str>)>,
}

/// Allocate inventory supplies optimally across all obstacles, quest curios, and interactive
/// curios along `node_path`, computing exact supply demands, expected item yields, and waypoint details.
fn allocate_path_interactions(
    snap: &ExpeditionSnapshot,
    graph: &TileGraph,
    mode: PlanMode,
    node_path: &[usize],
    quest_map: &HashMap<usize, TargetSpec>,
    gated_loot: Option<&[usize]>,
    loc: &GameLocalization,
) -> PathInteractionAllocation {
    let mut unique_visited: Vec<usize> = Vec::new();
    let mut seen_visit = HashSet::new();
    let mut obstacles_on_path = 0usize;

    for (step_idx, &nid) in node_path.iter().enumerate() {
        if seen_visit.insert(nid) {
            unique_visited.push(nid);
            if step_idx > 0 && graph.nodes[nid].content == TileContent::Obstacle {
                obstacles_on_path += 1;
            }
        }
    }

    let mut remaining_supplies: HashMap<String, i32> = snap
        .supplies
        .iter()
        .map(|(k, v)| (k.clone(), v.amount))
        .collect();
    let mut supply_demand: HashMap<String, usize> = HashMap::new();

    // 1. Reserve mandatory quest interaction supplies first (e.g. torch for cc_hive_quest)
    for &nid in &unique_visited {
        if let Some(req_sup) = quest_map
            .get(&nid)
            .filter(|target| target.kind == WaypointKind::Quest)
            .and_then(|target| target.recommended_supply.as_deref())
        {
            *supply_demand.entry(req_sup.to_string()).or_insert(0) += 1;
            if let Some(cnt) = remaining_supplies.get_mut(req_sup) {
                *cnt = (*cnt - 1).max(0);
            }
        }
    }

    // 2. Reserve shovels for corridor obstacles crossed along the path
    if obstacles_on_path > 0 {
        *supply_demand.entry("shovel".to_string()).or_insert(0) += obstacles_on_path;
        if let Some(shovels) = remaining_supplies.get_mut("shovel") {
            let reserved = (obstacles_on_path as i32).min(*shovels).max(0);
            *shovels -= reserved;
        }
    }

    // 3. Collect all non-quest interactive curios along `unique_visited` and run exact DP
    let mut dp_items = Vec::new();
    for &nid in &unique_visited {
        let prof = graph.nodes[nid].profile;
        if prof.has_any_action() {
            let coverage_weight = match mode {
                PlanMode::FastestQuest => 1,
                PlanMode::SafeMaxProfit => 0,
                PlanMode::BountyRaid => gated_loot.map_or(0, |loot| loot[nid] as i64),
            };
            dp_items.push(SupplyDpItem {
                node: nid,
                prof,
                coverage_weight,
            });
        }
    }

    let assigned_supplies = solve_supply_allocation_dp(&dp_items, &remaining_supplies);

    let mut chosen_by_node: HashMap<usize, (CurioOutcome, Option<&'static str>)> = HashMap::new();
    let mut expected_units = LootUnits::ZERO;
    let mut total_routing_weight = 0_i32;

    for (item, assigned) in dp_items.iter().zip(assigned_supplies) {
        let out = item.prof.outcome_for(assigned);
        if !out.is_actionable() {
            continue;
        }
        if let Some(sup_id) = assigned {
            *supply_demand.entry(sup_id.to_string()).or_insert(0) += 1;
        }
        expected_units = expected_units.add(out.loot);
        total_routing_weight += out.routing_weight();
        chosen_by_node.insert(item.node, (out, assigned));
    }

    // 4. Materialize ordered waypoint specs along `unique_visited`
    let mut waypoint_specs = Vec::new();
    for &nid in &unique_visited {
        let node = &graph.nodes[nid];
        if let Some(qt_base) = quest_map.get(&nid) {
            let mut qt = qt_base.clone();
            if let Some(&(out, chosen_supply)) = chosen_by_node.get(&nid) {
                qt.expected_loot = qt.expected_loot.add(out.loot);
                qt.routing_weight += out.routing_weight();
                if qt.recommended_supply.is_none() {
                    qt.recommended_supply = chosen_supply.map(str::to_string);
                    qt.recommended_supply_name = chosen_supply.map(|s| loc.supply_name(s));
                }
                let loot_note = if let Some(sup) = chosen_supply {
                    format!("用{}", loc.supply_name(sup))
                } else {
                    "顺路搜刮".into()
                };
                qt.detail = format!("{} · {}", qt.detail, loot_note);
            }
            waypoint_specs.push(qt);
        } else if let Some(&(out, chosen_supply)) = chosen_by_node.get(&nid) {
            waypoint_specs.push(TargetSpec::loot(nid, node, out, chosen_supply, loc));
        }
    }

    let mut supplies_needed: Vec<SupplyUsage> = supply_demand
        .into_iter()
        .filter(|(_, needed)| *needed > 0)
        .map(|(id, needed)| {
            let in_stock = snap.supply_count(&id);
            SupplyUsage {
                name_zh: loc.supply_name(&id),
                id,
                needed,
                in_stock,
            }
        })
        .collect();
    supplies_needed.sort_by(|a, b| {
        supply_display_order(&a.id)
            .cmp(&supply_display_order(&b.id))
            .then_with(|| a.id.cmp(&b.id))
    });

    PathInteractionAllocation {
        waypoint_specs,
        expected_units,
        total_routing_weight,
        has_unassigned_stops: chosen_by_node.len() < dp_items.len(),
        supplies_needed,
        chosen_by_node,
    }
}

// ============================================================================
// Mode 2: Combat-Avoidance Safe Scavenging Route
// ============================================================================

const HAZARD_AVOID_WEIGHT: i64 = 1_000_000;

// Combat hazards are handled separately by each mode's access rules.
fn profit_step_cost(content: TileContent, shovels: i32, food: i32, triggered: bool) -> i64 {
    let mut cost = 4;
    if content == TileContent::Obstacle {
        cost += if shovels > 0 { 35 } else { 200 };
    }
    if triggered {
        cost += if food >= 4 { 24 } else { 110 };
    }
    cost
}

fn plan_safe_max_profit(
    snap: &ExpeditionSnapshot,
    graph: &TileGraph,
    start_node: usize,
    loc: &GameLocalization,
) -> AutoRoutePlan {
    let (quest_targets, required_count, quest_desc) = identify_quest_targets(snap, graph, loc);

    // If the quest is already completed, plan a sweep without combat hazards before returning.
    if required_count == 0 {
        return plan_post_quest_safe_profit(snap, graph, start_node, &quest_desc, loc);
    }

    let total_quest_before = quest_targets.len();
    let (hazard_sets, reachable_quests) =
        compute_min_mandatory_hazards(snap, graph, start_node, quest_targets, required_count);
    let mut warnings = Vec::new();
    if reachable_quests.len() < total_quest_before {
        warnings.push("部分任务目标在当前地图拓扑中无法连通，已仅规划可达目标。".into());
    }

    let effective_required = required_count.min(reachable_quests.len());
    if effective_required == 0 {
        return empty_plan(
            PlanMode::SafeMaxProfit,
            graph,
            start_node,
            false,
            false,
            "无法找到通往剩余任务目标的可行路径。".into(),
            warnings,
        );
    }

    // Block every hazard outside the selected minimum set.
    let mut best_plan: Option<(AutoRoutePlan, i32)> = None;
    for allowed_hazards in &hazard_sets {
        let Some((plan, rank)) = solve_joint_quest_and_profit_on_allowed_hazards(
            snap,
            graph,
            start_node,
            &reachable_quests,
            effective_required,
            &quest_desc,
            allowed_hazards,
            warnings.clone(),
            loc,
        ) else {
            continue;
        };
        if best_plan.as_ref().is_none_or(|(best, best_rank)| {
            plan.safe_sort_key(rank) < best.safe_sort_key(*best_rank)
        }) {
            best_plan = Some((plan, rank));
        }
    }

    best_plan.map(|(plan, _)| plan).unwrap_or_else(|| {
        empty_plan(
            PlanMode::SafeMaxProfit,
            graph,
            start_node,
            false,
            false,
            "未能生成潜行搜刮路线。".into(),
            warnings,
        )
    })
}

/// Return equally minimal sets of distinct combat hazards and the reachable quest targets.
/// FastestQuest and SafeMaxProfit share this baseline for counting extra hazards.
fn compute_min_mandatory_hazards(
    snap: &ExpeditionSnapshot,
    graph: &TileGraph,
    start_node: usize,
    quest_targets: Vec<TargetSpec>,
    required_count: usize,
) -> (Vec<BTreeSet<usize>>, Vec<TargetSpec>) {
    let shovels = snap.supply_count("shovel");
    let food = snap.supply_count("food");

    let hazard_first_cost = |v: usize, triggered: bool| -> Option<i64> {
        let node = &graph.nodes[v];
        let mut cost = profit_step_cost(node.content, shovels, food, triggered);
        if v != start_node && node.has_combat_hazard() {
            cost += HAZARD_AVOID_WEIGHT;
        }
        Some(cost)
    };

    let start_dijk = run_dijkstra_hunger_aware(snap, graph, start_node, hazard_first_cost);
    let reachable_quests: Vec<_> = quest_targets
        .into_iter()
        .filter(|t| start_dijk.dist[t.node] < i64::MAX)
        .collect();
    let effective_required = required_count.min(reachable_quests.len());
    if effective_required == 0 {
        return (Vec::new(), reachable_quests);
    }

    let q = reachable_quests.len();
    let mut q_points = Vec::with_capacity(q + 1);
    q_points.push(start_node);
    for t in &reachable_quests {
        q_points.push(t.node);
    }

    let mut q_dijks = Vec::with_capacity(q + 1);
    q_dijks.push(start_dijk);
    for t in &reachable_quests {
        q_dijks.push(run_dijkstra(graph, t.node, hazard_first_cost));
    }

    let (q_pair_dist, q_cover_mask) = build_pairwise_tables(&q_points, &q_dijks);

    let init_orders: Vec<Vec<usize>> = if q <= 15 {
        solve_exact_subset_tsp(q, effective_required, &q_pair_dist, &q_cover_mask)
    } else {
        vec![solve_heuristic_subset_tsp(
            q,
            effective_required,
            &q_pair_dist,
            &q_dijks,
            &q_points,
        )]
    };

    let mut min_hazards = usize::MAX;
    let mut hazard_sets = Vec::new();
    let mut register_path = |path: &[usize]| {
        let hazards = collect_unique_hazards(path, start_node, graph);
        if hazards.len() < min_hazards {
            min_hazards = hazards.len();
            hazard_sets.clear();
        }
        if hazards.len() == min_hazards && !hazard_sets.contains(&hazards) {
            hazard_sets.push(hazards);
        }
    };

    for order in &init_orders {
        let stitched = stitch_node_path(start_node, order, &q_points, &q_dijks);
        register_path(&stitched);
    }

    // Loot on a hazard tile belongs to no safe zone. Consider it separately so a
    // guarded chest can win a tie between routes with the same hazard count.
    let safe_zones = find_valuable_safe_zones(snap, graph, start_node);
    let mut guarded_loot = Vec::new();
    for (i, node) in graph.nodes.iter().enumerate() {
        if node.has_combat_hazard() && !q_points.contains(&i) && q_dijks[0].dist[i] < i64::MAX {
            let (out, _) = node.profile.best_interaction(|s| snap.supply_count(s));
            if out.is_actionable() {
                guarded_loot.push((Reverse(out.routing_weight()), i));
            }
        }
    }
    guarded_loot.sort_unstable();
    let anchors = safe_zones
        .into_iter()
        .chain(guarded_loot.into_iter().map(|(_, i)| i));
    for anchor in anchors.take(8) {
        if let Some(alt_path) = find_min_hazard_quest_path_via_anchor(
            graph,
            start_node,
            &reachable_quests,
            effective_required,
            anchor,
            &q_points,
            &q_dijks,
            hazard_first_cost,
        ) {
            register_path(&alt_path);
        }
    }

    (hazard_sets, reachable_quests)
}

/// Post-quest curio sweep without combat hazards.
fn plan_post_quest_safe_profit(
    snap: &ExpeditionSnapshot,
    graph: &TileGraph,
    start_node: usize,
    quest_desc: &str,
    loc: &GameLocalization,
) -> AutoRoutePlan {
    let shovels = snap.supply_count("shovel");
    let food = snap.supply_count("food");

    let safe_edge_cost = |v: usize, triggered: bool| -> Option<i64> {
        let node = &graph.nodes[v];
        if v != start_node && node.has_combat_hazard() {
            return None;
        }
        Some(profit_step_cost(node.content, shovels, food, triggered))
    };

    let start_dijk = run_dijkstra_hunger_aware(snap, graph, start_node, safe_edge_cost);
    let empty_allowed = BTreeSet::new();
    let all_candidates =
        collect_profit_candidates(snap, graph, start_node, &start_dijk, &empty_allowed, loc);
    let warnings = Vec::new();

    if all_candidates.is_empty() {
        return empty_plan(
            PlanMode::SafeMaxProfit,
            graph,
            start_node,
            true,
            true,
            format!("{quest_desc}：已完成，周边无零战搜刮点"),
            warnings,
        );
    }

    let m_all = all_candidates.len();
    let mut point_nodes = Vec::with_capacity(m_all + 1);
    point_nodes.push(start_node);
    for c in &all_candidates {
        point_nodes.push(c.node);
    }

    let mut dijks = Vec::with_capacity(m_all + 1);
    dijks.push(start_dijk);
    for c in &all_candidates {
        dijks.push(run_dijkstra(graph, c.node, safe_edge_cost));
    }

    let mut pair_dist = vec![vec![i64::MAX; m_all + 1]; m_all + 1];
    for i in 0..=m_all {
        for j in 0..=m_all {
            pair_dist[i][j] = dijks[i].dist[point_nodes[j]];
        }
    }

    let mut candidate_orders: Vec<Vec<usize>> = Vec::new();
    let mut dp_indices: Vec<usize> = (0..m_all).collect();
    if dp_indices.len() > 14 {
        dp_indices.sort_by(|&a, &b| {
            let net_a = all_candidates[a].routing_weight as i64 - pair_dist[0][a + 1];
            let net_b = all_candidates[b].routing_weight as i64 - pair_dist[0][b + 1];
            net_b.cmp(&net_a)
        });
        dp_indices.truncate(14);
    }
    candidate_orders.extend(solve_exact_joint_quest_profit_dp(
        snap,
        graph,
        0,
        0,
        dp_indices.len(),
        &dp_indices,
        &all_candidates,
        &pair_dist,
        &dijks,
        &point_nodes,
    ));

    if m_all > 14 {
        let greedy_order = solve_greedy_profit_order(&all_candidates, &pair_dist);
        if !greedy_order.is_empty() {
            candidate_orders.push(greedy_order);
        }
    }

    let empty_quests = HashMap::new();
    let mut best_plan: Option<(AutoRoutePlan, i32)> = None;
    for order in candidate_orders {
        if order.is_empty() {
            continue;
        }
        let stitched = stitch_node_path(start_node, &order, &point_nodes, &dijks);
        let (mut plan, rank) = build_auto_plan_from_path(
            snap,
            graph,
            PlanMode::SafeMaxProfit,
            &stitched,
            &empty_quests,
            quest_desc,
            warnings.clone(),
            loc,
        );
        plan.completed = true;
        if rank > 0
            && best_plan.as_ref().is_none_or(|(best, best_rank)| {
                plan.safe_sort_key(rank) < best.safe_sort_key(*best_rank)
            })
        {
            best_plan = Some((plan, rank));
        }
    }

    best_plan.map(|(plan, _)| plan).unwrap_or_else(|| {
        empty_plan(
            PlanMode::SafeMaxProfit,
            graph,
            start_node,
            true,
            true,
            format!("{quest_desc}：已完成，可直接回城"),
            warnings,
        )
    })
}

fn collect_unique_hazards(
    node_path: &[usize],
    start_node: usize,
    graph: &TileGraph,
) -> BTreeSet<usize> {
    let mut set = BTreeSet::new();
    for &nid in node_path.iter().skip(1) {
        if nid != start_node && graph.nodes[nid].has_combat_hazard() {
            set.insert(nid);
        }
    }
    set
}

fn build_pairwise_tables(
    point_nodes: &[usize],
    dijks: &[DijkstraResult],
) -> (Vec<Vec<i64>>, Vec<Vec<u32>>) {
    let n = point_nodes.len();
    let m = n.saturating_sub(1);
    let mut pair_dist = vec![vec![i64::MAX; n]; n];
    let mut cover_mask = vec![vec![0_u32; n]; n];
    let mut node_to_bit: HashMap<usize, u32> = HashMap::new();
    for (i, &nid) in point_nodes.iter().skip(1).enumerate() {
        if i < 31 {
            node_to_bit.insert(nid, 1_u32 << i);
        }
    }

    for i in 0..n {
        for j in 0..n {
            let d = dijks[i].dist[point_nodes[j]];
            pair_dist[i][j] = d;
            if d < i64::MAX
                && m <= 31
                && let Some(path) = dijks[i].reconstruct_path(point_nodes[i], point_nodes[j])
            {
                let mut mask = 0_u32;
                for &nid in &path {
                    if let Some(&bit) = node_to_bit.get(&nid) {
                        mask |= bit;
                    }
                }
                cover_mask[i][j] = mask;
            }
        }
    }
    (pair_dist, cover_mask)
}

/// Find connected components free of combat hazards ("Safe Zones") containing lootable curios/treasures,
/// returning each zone's richest anchor node sorted by total zone loot potential descending.
fn find_valuable_safe_zones(
    snap: &ExpeditionSnapshot,
    graph: &TileGraph,
    start_node: usize,
) -> Vec<usize> {
    let n = graph.nodes.len();
    let mut visited = vec![false; n];
    let mut zones: Vec<(i32, usize)> = Vec::new();

    for i in 0..n {
        if visited[i] || (i != start_node && graph.nodes[i].has_combat_hazard()) {
            continue;
        }
        let mut queue = VecDeque::new();
        queue.push_back(i);
        visited[i] = true;

        let mut total_pot = 0_i32;
        let mut best_anchor: Option<(i32, usize)> = None;

        while let Some(u) = queue.pop_front() {
            let node = &graph.nodes[u];
            if !node.has_combat_hazard() {
                let (out, _) = node.profile.best_interaction(|s| snap.supply_count(s));
                let val = out.routing_weight();
                if val > 0 {
                    total_pot += val;
                    if best_anchor.is_none_or(|(bv, _)| val > bv) {
                        best_anchor = Some((val, u));
                    }
                }
            }
            for &v in &graph.adj[u] {
                if !visited[v] && (v == start_node || !graph.nodes[v].has_combat_hazard()) {
                    visited[v] = true;
                    queue.push_back(v);
                }
            }
        }

        if let Some((_, anchor)) = best_anchor
            && total_pot > 0
        {
            zones.push((total_pot, anchor));
        }
    }

    zones.sort_by_key(|a| std::cmp::Reverse(a.0));
    zones.into_iter().map(|(_, anchor)| anchor).collect()
}

/// Find a minimum-hazard path from `start_node` that visits `anchor_node` AND completes
/// `effective_required` targets from `quest_targets` (ending at a quest target).
#[allow(clippy::too_many_arguments)]
fn find_min_hazard_quest_path_via_anchor<F>(
    graph: &TileGraph,
    start_node: usize,
    quest_targets: &[TargetSpec],
    effective_required: usize,
    anchor_node: usize,
    q_points: &[usize],
    q_dijks: &[DijkstraResult],
    hazard_first_cost: F,
) -> Option<Vec<usize>>
where
    F: Fn(usize, bool) -> Option<i64> + Copy,
{
    let q = quest_targets.len();
    let dijk_anchor = run_dijkstra(graph, anchor_node, hazard_first_cost);
    if q_dijks[0].dist[anchor_node] == i64::MAX {
        return None;
    }

    let mut points = Vec::with_capacity(q + 2);
    points.extend_from_slice(q_points);
    points.push(anchor_node);

    let mut dijks_refs: Vec<&DijkstraResult> = Vec::with_capacity(q + 2);
    for d in q_dijks {
        dijks_refs.push(d);
    }
    dijks_refs.push(&dijk_anchor);

    let m = q + 1; // 0..q = quests, q = anchor
    let mut pair_dist = vec![vec![i64::MAX; m + 1]; m + 1];
    let mut cover_mask = vec![vec![0_u32; m + 1]; m + 1];
    let mut node_to_bit: HashMap<usize, u32> = HashMap::new();
    for (i, &nid) in points.iter().skip(1).enumerate() {
        if i < 31 {
            node_to_bit.insert(nid, 1_u32 << i);
        }
    }

    for i in 0..=m {
        for j in 0..=m {
            let d = dijks_refs[i].dist[points[j]];
            pair_dist[i][j] = d;
            if d < i64::MAX
                && m <= 31
                && let Some(path) = dijks_refs[i].reconstruct_path(points[i], points[j])
            {
                let mut mask = 0_u32;
                for &nid in &path {
                    if let Some(&bit) = node_to_bit.get(&nid) {
                        mask |= bit;
                    }
                }
                cover_mask[i][j] = mask;
            }
        }
    }

    let order: Vec<usize> = if m <= 14 {
        let num_masks = 1usize << m;
        let inf = i64::MAX / 4;
        let mut dp = vec![vec![inf; m]; num_masks];
        let mut parent: Vec<Vec<Option<(usize, usize)>>> = vec![vec![None; m]; num_masks];

        for j in 0..m {
            let d = pair_dist[0][j + 1];
            if d < inf {
                let mask = (cover_mask[0][j + 1] as usize) | (1 << j);
                if d < dp[mask][j] {
                    dp[mask][j] = d;
                    parent[mask][j] = Some((0, usize::MAX));
                }
            }
        }

        for mask in 1..num_masks {
            for last in 0..m {
                let cur_cost = dp[mask][last];
                if cur_cost >= inf {
                    continue;
                }
                for next in 0..m {
                    if (mask & (1 << next)) != 0 {
                        continue;
                    }
                    let step = pair_dist[last + 1][next + 1];
                    if step >= inf {
                        continue;
                    }
                    let next_mask =
                        mask | (cover_mask[last + 1][next + 1] as usize) | (1 << next);
                    let cand = cur_cost + step;
                    if cand < dp[next_mask][next] {
                        dp[next_mask][next] = cand;
                        parent[next_mask][next] = Some((mask, last));
                    }
                }
            }
        }

        let quest_mask = (1usize << q) - 1;
        let anchor_bit = 1usize << q;
        let mut best: Option<(i64, usize, usize)> = None;
        for (mask, row) in dp.iter().enumerate().skip(1) {
            if (mask & anchor_bit) == 0 {
                continue;
            }
            if ((mask & quest_mask).count_ones() as usize) < effective_required {
                continue;
            }
            for (last, &c) in row.iter().enumerate().take(q) {
                if c < inf && best.is_none_or(|(bc, _, _)| c < bc) {
                    best = Some((c, mask, last));
                }
            }
        }

        let (_, mut mask, mut last) = best?;
        let mut seq = Vec::new();
        while let Some((pm, pl)) = parent[mask][last] {
            seq.push(last);
            if pl == usize::MAX {
                break;
            }
            mask = pm;
            last = pl;
        }
        seq.reverse();
        seq
    } else {
        // Large-map heuristic: insert anchor into quest-only sequence at minimum hazard-cost position
        let mut base = solve_heuristic_subset_tsp(
            q,
            effective_required,
            &pair_dist[..=q],
            q_dijks,
            q_points,
        );
        if base.is_empty() {
            return None;
        }
        let mut best_pos = 0usize;
        let mut best_delta = i64::MAX;
        for pos in 0..base.len() {
            let prev_pt = if pos == 0 { 0 } else { base[pos - 1] + 1 };
            let next_pt = base[pos] + 1;
            let old = pair_dist[prev_pt][next_pt];
            let new = pair_dist[prev_pt][q + 1].saturating_add(pair_dist[q + 1][next_pt]);
            let delta = new.saturating_sub(old);
            if delta < best_delta {
                best_delta = delta;
                best_pos = pos;
            }
        }
        base.insert(best_pos, q);
        base
    };

    let mut full = vec![start_node];
    let mut cur_pt = 0usize;
    for &t_idx in &order {
        let next_pt = t_idx + 1;
        if let Some(leg) = dijks_refs[cur_pt].reconstruct_path(points[cur_pt], points[next_pt]) {
            full.extend(leg.into_iter().skip(1));
        }
        cur_pt = next_pt;
    }
    Some(full)
}

/// Collect reachable interactive curio candidates using exact DP supply allocation.
fn collect_profit_candidates(
    snap: &ExpeditionSnapshot,
    graph: &TileGraph,
    start_node: usize,
    start_dijk: &DijkstraResult,
    allowed_hazards: &BTreeSet<usize>,
    loc: &GameLocalization,
) -> Vec<TargetSpec> {
    let mut raw_candidates: Vec<(i64, SupplyDpItem)> = Vec::new();
    for (idx, n) in graph.nodes.iter().enumerate() {
        if start_dijk.dist[idx] == i64::MAX {
            continue;
        }
        if idx != start_node && n.has_combat_hazard() && !allowed_hazards.contains(&idx) {
            continue;
        }
        let profile = n.profile;
        let (out, _) = profile.best_interaction(|s| snap.supply_count(s));
        if out.is_actionable() {
            raw_candidates.push((
                start_dijk.dist[idx],
                SupplyDpItem {
                    node: idx,
                    prof: profile,
                    coverage_weight: 0,
                },
            ));
        }
    }

    raw_candidates.sort_by_key(|(dist, item)| (*dist, item.node));
    let dp_items: Vec<SupplyDpItem> = raw_candidates.into_iter().map(|(_, item)| item).collect();
    let available_supplies: HashMap<String, i32> = snap
        .supplies
        .iter()
        .map(|(k, v)| (k.clone(), v.amount))
        .collect();

    let assigned = solve_supply_allocation_dp(&dp_items, &available_supplies);
    let allow_spatial_alternatives = dp_items.len() <= 14;

    let mut candidates = Vec::new();
    for (item, dp_sup) in dp_items.iter().zip(assigned) {
        let node = &graph.nodes[item.node];
        let p = item.prof;

        let (chosen_out, chosen_supply) = match dp_sup {
            Some(s) => (p.outcome_for(Some(s)), Some(s)),
            None if p.bare.is_actionable() => (p.bare, None),
            None if allow_spatial_alternatives => p.best_interaction(|s| snap.supply_count(s)),
            None => (CurioOutcome::NONE, None),
        };

        if !chosen_out.is_actionable() {
            continue;
        }

        candidates.push(TargetSpec::loot(
            item.node,
            node,
            chosen_out,
            chosen_supply,
            loc,
        ));
    }

    candidates
}

/// On the restricted graph allowing ONLY `allowed_hazards` (zero extra hazards!), jointly solve
/// completing `effective_required` quest targets AND collecting the best subset of safe curios.
#[allow(clippy::too_many_arguments)]
fn solve_joint_quest_and_profit_on_allowed_hazards(
    snap: &ExpeditionSnapshot,
    graph: &TileGraph,
    start_node: usize,
    quest_targets: &[TargetSpec],
    effective_required: usize,
    quest_desc: &str,
    allowed_hazards: &BTreeSet<usize>,
    warnings: Vec<String>,
    loc: &GameLocalization,
) -> Option<(AutoRoutePlan, i32)> {
    let shovels = snap.supply_count("shovel");
    let food = snap.supply_count("food");

    let allowed_edge_cost = |v: usize, triggered: bool| -> Option<i64> {
        let node = &graph.nodes[v];
        if v != start_node && node.has_combat_hazard() && !allowed_hazards.contains(&v) {
            return None;
        }
        Some(profit_step_cost(node.content, shovels, food, triggered))
    };

    let start_dijk = run_dijkstra_hunger_aware(snap, graph, start_node, allowed_edge_cost);

    let mut quest_items: Vec<TargetSpec> = quest_targets
        .iter()
        .filter(|t| start_dijk.dist[t.node] < i64::MAX)
        .cloned()
        .collect();
    if quest_items.len() < effective_required {
        return None;
    }

    let profit_candidates =
        collect_profit_candidates(snap, graph, start_node, &start_dijk, allowed_hazards, loc);

    let base_quest_map: HashMap<usize, TargetSpec> =
        quest_items.iter().map(|t| (t.node, t.clone())).collect();

    // Merge expected loot onto quest targets that share the same tile (e.g. BattleAndTreasure in cleanse)
    let quest_node_idx: HashMap<usize, usize> = quest_items
        .iter()
        .enumerate()
        .map(|(i, t)| (t.node, i))
        .collect();
    let mut extra_profits: Vec<TargetSpec> = Vec::new();
    for p in profit_candidates {
        if let Some(&qi) = quest_node_idx.get(&p.node) {
            let qt = &mut quest_items[qi];
            qt.expected_loot = qt.expected_loot.add(p.expected_loot);
            qt.routing_weight += p.routing_weight;
            if qt.recommended_supply.is_none() {
                qt.recommended_supply = p.recommended_supply;
                qt.recommended_supply_name = p.recommended_supply_name;
            }
        } else {
            extra_profits.push(p);
        }
    }

    let q = quest_items.len();
    let p_all = extra_profits.len();
    let mut all_targets = Vec::with_capacity(q + p_all);
    all_targets.extend(quest_items);
    all_targets.extend(extra_profits);

    let m_all = all_targets.len();
    let mut point_nodes = Vec::with_capacity(m_all + 1);
    point_nodes.push(start_node);
    for t in &all_targets {
        point_nodes.push(t.node);
    }

    let mut dijks = Vec::with_capacity(m_all + 1);
    dijks.push(start_dijk);
    for t in &all_targets {
        dijks.push(run_dijkstra(graph, t.node, allowed_edge_cost));
    }

    let mut pair_dist = vec![vec![i64::MAX; m_all + 1]; m_all + 1];
    for i in 0..=m_all {
        for j in 0..=m_all {
            pair_dist[i][j] = dijks[i].dist[point_nodes[j]];
        }
    }

    let mut candidate_orders: Vec<Vec<usize>> = Vec::new();

    if m_all <= 14 {
        let all_idx: Vec<usize> = (0..m_all).collect();
        candidate_orders.extend(solve_exact_joint_quest_profit_dp(
            snap,
            graph,
            q,
            effective_required,
            q,
            &all_idx,
            &all_targets,
            &pair_dist,
            &dijks,
            &point_nodes,
        ));
    } else {
        // Hybrid for large maps:
        // 1) If q <= 13, exact joint DP with all q quests + top (14 - q) highest-yield spots
        if q <= 13 {
            let mut p_indices: Vec<usize> = (q..m_all).collect();
            p_indices.sort_by_key(|&idx| std::cmp::Reverse(all_targets[idx].routing_weight));
            p_indices.truncate(14 - q);
            let mut subset: Vec<usize> = (0..q).collect();
            subset.extend(p_indices);
            candidate_orders.extend(solve_exact_joint_quest_profit_dp(
                snap,
                graph,
                q,
                effective_required,
                q,
                &subset,
                &all_targets,
                &pair_dist,
                &dijks,
                &point_nodes,
            ));
        }

        // 2) Full-set quest backbone + greedy best-position insertion of ALL worthwhile spots
        if let Some(ins_order) = solve_insertion_quest_profit(
            q,
            effective_required,
            &all_targets,
            &pair_dist,
            &dijks,
            &point_nodes,
        ) {
            candidate_orders.push(ins_order);
        }
    }

    let mut best_plan: Option<(AutoRoutePlan, i32)> = None;
    for order in candidate_orders {
        if order.is_empty() {
            continue;
        }
        let stitched = stitch_node_path(start_node, &order, &point_nodes, &dijks);
        let (plan, rank) = build_auto_plan_from_path(
            snap,
            graph,
            PlanMode::SafeMaxProfit,
            &stitched,
            &base_quest_map,
            quest_desc,
            warnings.clone(),
            loc,
        );
        if best_plan.as_ref().is_none_or(|(best, best_rank)| {
            plan.safe_sort_key(rank) < best.safe_sort_key(*best_rank)
        }) {
            best_plan = Some((plan, rank));
        }
    }

    best_plan
}

/// Competing stops can be spatial alternatives. Rank their *joint* yield
/// before truncating the candidate list, so a single supply is never credited
/// to multiple stops. Only recompute matching for subsets of competing items.
fn subset_routing_weights(
    snap: &ExpeditionSnapshot,
    graph: &TileGraph,
    subset: &[usize],
    targets: &[TargetSpec],
) -> Vec<i64> {
    let mut stock: HashMap<_, _> = snap
        .supplies
        .iter()
        .map(|(id, s)| (id.clone(), s.amount))
        .collect();
    let mut consumers = HashMap::<&str, usize>::new();
    for (bit, &index) in subset.iter().enumerate() {
        let target = &targets[index];
        let node = &graph.nodes[target.node];
        if target.kind == WaypointKind::Quest
            && let Some(id) = target.recommended_supply.as_deref()
            && let Some(n) = stock.get_mut(id)
        {
            *n = (*n - 1).max(0);
        }
        for (id, _) in [node.profile.rec, node.profile.alt].into_iter().flatten() {
            *consumers.entry(id).or_default() |= 1 << bit;
        }
    }

    let mut competing = 0;
    for (id, mask) in consumers {
        let available = stock.get(id).copied().unwrap_or(0);
        if available > 0 && available < mask.count_ones() as i32 {
            competing |= mask;
        }
    }

    let individual: Vec<i64> = subset
        .iter()
        .map(|&i| {
            let target = &targets[i];
            let profile = graph.nodes[target.node].profile;
            if profile.rec.is_some() {
                let (out, _) = profile.best_interaction(|s| stock.get(s).copied().unwrap_or(0));
                i64::from(out.routing_weight())
            } else {
                i64::from(target.routing_weight)
            }
        })
        .collect();

    let mut weights = vec![0; 1 << subset.len()];
    let mut items = Vec::new();
    for mask in 1usize..weights.len() {
        let independent = mask & !competing;
        if independent != 0 {
            let bit = independent.trailing_zeros() as usize;
            weights[mask] = weights[mask ^ (1 << bit)] + individual[bit];
            continue;
        }
        items.clear();
        for (bit, &index) in subset.iter().enumerate() {
            if mask & (1 << bit) != 0 {
                let node = targets[index].node;
                items.push(SupplyDpItem {
                    node,
                    prof: graph.nodes[node].profile,
                    coverage_weight: 0,
                });
            }
        }
        let assigned = solve_supply_allocation_dp(&items, &stock);
        weights[mask] = items
            .iter()
            .zip(assigned)
            .map(|(item, sup)| i64::from(item.prof.outcome_for(sup).routing_weight()))
            .sum();
    }
    weights
}

/// Visit at least `effective_required` of the first `q` targets and finish at
/// one of the first `last_limit` stops. Other pickups are optional.
#[allow(clippy::too_many_arguments)]
fn solve_exact_joint_quest_profit_dp(
    snap: &ExpeditionSnapshot,
    graph: &TileGraph,
    q: usize,
    effective_required: usize,
    last_limit: usize,
    subset_indices: &[usize],
    all_targets: &[TargetSpec],
    pair_dist: &[Vec<i64>],
    dijks: &[DijkstraResult],
    point_nodes: &[usize],
) -> Vec<Vec<usize>> {
    let k = subset_indices.len();
    if k == 0 || q > k {
        return Vec::new();
    }

    let mut node_to_bit: HashMap<usize, u32> = HashMap::new();
    for (local_i, &orig_i) in subset_indices.iter().enumerate() {
        node_to_bit.insert(all_targets[orig_i].node, 1_u32 << local_i);
    }

    let mut sub_cover = vec![vec![0_u32; k + 1]; k + 1];
    let pt_idx = |local: usize| -> usize {
        if local == 0 {
            0
        } else {
            subset_indices[local - 1] + 1
        }
    };

    for (i, cover_row) in sub_cover.iter_mut().enumerate() {
        let pi = pt_idx(i);
        for (j, cell) in cover_row.iter_mut().enumerate().skip(1) {
            let pj = pt_idx(j);
            if pair_dist[pi][pj] < i64::MAX
                && let Some(path) = dijks[pi].reconstruct_path(point_nodes[pi], point_nodes[pj])
            {
                let mut mask = 0_u32;
                for &nid in &path {
                    if let Some(&bit) = node_to_bit.get(&nid) {
                        mask |= bit;
                    }
                }
                *cell = mask;
            }
        }
    }

    let num_masks = 1usize << k;
    let inf = i64::MAX / 4;
    let mut dp = vec![vec![inf; k]; num_masks];
    let mut parent: Vec<Vec<Option<(usize, usize)>>> = vec![vec![None; k]; num_masks];

    let mask_value = subset_routing_weights(snap, graph, subset_indices, all_targets);

    for j in 0..k {
        let pj = pt_idx(j + 1);
        let d = pair_dist[0][pj];
        if d < inf {
            let mask = (sub_cover[0][j + 1] as usize) | (1 << j);
            if d < dp[mask][j] {
                dp[mask][j] = d;
                parent[mask][j] = Some((0, usize::MAX));
            }
        }
    }

    for mask in 1..num_masks {
        for last in 0..k {
            let cur_cost = dp[mask][last];
            if cur_cost >= inf {
                continue;
            }
            let p_last = pt_idx(last + 1);
            for next in 0..k {
                if (mask & (1 << next)) != 0 {
                    continue;
                }
                let p_next = pt_idx(next + 1);
                let step = pair_dist[p_last][p_next];
                if step >= inf {
                    continue;
                }
                let next_mask = mask | (sub_cover[last + 1][next + 1] as usize) | (1 << next);
                let cand = cur_cost + step;
                if cand < dp[next_mask][next] {
                    dp[next_mask][next] = cand;
                    parent[next_mask][next] = Some((mask, last));
                }
            }
        }
    }

    let quest_mask = (1usize << q) - 1;
    let mut ranked: Vec<(i64, usize, usize)> = Vec::new();
    for (mask, row) in dp.iter().enumerate().skip(1) {
        if ((mask & quest_mask).count_ones() as usize) < effective_required {
            continue;
        }
        let val = mask_value[mask];
        for (last, &cost) in row.iter().enumerate().take(last_limit) {
            if cost < inf {
                ranked.push((val - cost, mask, last));
            }
        }
    }
    ranked.sort_by_key(|a| std::cmp::Reverse(a.0));
    ranked.truncate(if q == 0 { 32 } else { 24 });

    let mut orders = Vec::new();
    let mut seen = HashSet::new();
    for (_, mut mask, mut last) in ranked {
        let mut seq = Vec::new();
        while let Some((prev_mask, prev_last)) = parent[mask][last] {
            seq.push(subset_indices[last]);
            if prev_last == usize::MAX {
                break;
            }
            mask = prev_mask;
            last = prev_last;
        }
        seq.reverse();
        if seen.insert(seq.clone()) {
            orders.push(seq);
        }
    }
    orders
}

/// Large-map solver: build optimal quest sequence, then greedily insert worthwhile zero-extra-hazard
/// stops at their best position before the final quest target.
fn solve_insertion_quest_profit(
    q: usize,
    effective_required: usize,
    all_targets: &[TargetSpec],
    pair_dist: &[Vec<i64>],
    dijks: &[DijkstraResult],
    point_nodes: &[usize],
) -> Option<Vec<usize>> {
    let q_points = &point_nodes[..=q];
    let q_dijks = &dijks[..=q];
    let (q_pair, q_cover) = build_pairwise_tables(q_points, q_dijks);

    let seq = if q <= 15 {
        solve_exact_subset_tsp(q, effective_required, &q_pair, &q_cover)
            .into_iter()
            .next()?
    } else {
        solve_heuristic_subset_tsp(q, effective_required, &q_pair, q_dijks, q_points)
    };
    if seq.is_empty() {
        return None;
    }

    Some(insert_profit_stops(
        seq,
        q,
        all_targets,
        pair_dist,
        dijks,
        point_nodes,
        true,
    ))
}

fn insert_profit_stops(
    mut seq: Vec<usize>,
    q: usize,
    all_targets: &[TargetSpec],
    pair_dist: &[Vec<i64>],
    dijks: &[DijkstraResult],
    point_nodes: &[usize],
    fixed_end: bool,
) -> Vec<usize> {
    let m_all = all_targets.len();
    let mut picked = vec![false; m_all];
    for &idx in &seq {
        picked[idx] = true;
    }

    // Mark any extra curio targets already passed through on the quest backbone
    let mut cur_pt = 0usize;
    let node_to_extra: HashMap<usize, usize> = all_targets
        .iter()
        .enumerate()
        .skip(q)
        .map(|(i, t)| (t.node, i))
        .collect();
    for &idx in &seq {
        if let Some(leg) = dijks[cur_pt].reconstruct_path(point_nodes[cur_pt], point_nodes[idx + 1])
        {
            for &nid in &leg {
                if let Some(&ei) = node_to_extra.get(&nid) {
                    picked[ei] = true;
                }
            }
        }
        cur_pt = idx + 1;
    }

    // Iteratively insert the remaining extra target with maximum positive routing gain
    loop {
        let mut best_ins: Option<(i64, usize, usize)> = None; // (gain, target_idx, insert_pos)
        for cand in q..m_all {
            if picked[cand] {
                continue;
            }
            let val = all_targets[cand].routing_weight as i64;
            for pos in 0..seq.len() + usize::from(!fixed_end) {
                let prev_pt = if pos == 0 { 0 } else { seq[pos - 1] + 1 };
                let d1 = pair_dist[prev_pt][cand + 1];
                let (old_c, d2) = seq.get(pos).map_or((0, 0), |&next| {
                    (pair_dist[prev_pt][next + 1], pair_dist[cand + 1][next + 1])
                });
                if old_c == i64::MAX || d1 == i64::MAX || d2 == i64::MAX {
                    continue;
                }
                let delta = d1 + d2 - old_c;
                let gain = val - delta;
                if gain > 0 && best_ins.is_none_or(|(bg, _, _)| gain > bg) {
                    best_ins = Some((gain, cand, pos));
                }
            }
        }
        let Some((_, cand, pos)) = best_ins else {
            break;
        };
        picked[cand] = true;
        seq.insert(pos, cand);
    }

    let prefix = seq.len() - usize::from(fixed_end);
    two_opt_improve(&mut seq[..prefix], pair_dist);
    seq
}

fn solve_greedy_profit_order(
    all_candidates: &[TargetSpec],
    pair_dist: &[Vec<i64>],
) -> Vec<usize> {
    let m = all_candidates.len();
    let mut picked = vec![false; m];
    let mut order = Vec::new();
    let mut cur_pt = 0usize;

    loop {
        let mut best_j = None;
        let mut best_gain = 0_i64;
        for j in 0..m {
            if picked[j] {
                continue;
            }
            let d = pair_dist[cur_pt][j + 1];
            if d == i64::MAX {
                continue;
            }
            let gain = all_candidates[j].routing_weight as i64 - d;
            if gain > best_gain {
                best_gain = gain;
                best_j = Some(j);
            }
        }
        let Some(j) = best_j else { break };
        picked[j] = true;
        order.push(j);
        cur_pt = j + 1;
    }

    two_opt_improve(&mut order, pair_dist);
    order
}

// ============================================================================
// Mode 3: Bounty Raid
// ============================================================================

// Only called for a selected loot interaction. One room or two corridor
// pickups are required per optional hazard.
fn bounty_loot_units(node: &TileNode) -> usize {
    if node.is_room || node.is_secret || node.content == TileContent::SecretTreasure {
        2
    } else {
        1
    }
}

fn bounty_reachable(graph: &TileGraph, start: usize, blocked: &[bool]) -> Vec<bool> {
    let mut reached = vec![false; graph.nodes.len()];
    let mut queue = VecDeque::from([start]);
    reached[start] = true;
    while let Some(u) = queue.pop_front() {
        for &v in &graph.adj[u] {
            if !blocked[v] && !reached[v] {
                reached[v] = true;
                queue.push_back(v);
            }
        }
    }
    reached
}

/// Close one optional hazard at a time, starting with the most distant.
/// Only loot that becomes unreachable counts. In an undirected map the regions
/// cut off by individual hazards are nested or disjoint. Reserve a quota for
/// every deeper hazard in the same region before crediting its entrance.
fn prune_bounty_hazards(
    graph: &TileGraph,
    start: usize,
    optional: &[usize],
    blocked: &mut [bool],
    loot: &[usize],
) -> Vec<bool> {
    let mut reached = bounty_reachable(graph, start, blocked);
    loop {
        let mut changed = false;
        for &hazard in optional {
            if !reached[hazard] {
                continue;
            }
            blocked[hazard] = true;
            let without = bounty_reachable(graph, start, blocked);
            let lost = |&i: &usize| reached[i] && !without[i];
            let hazard_count = optional.iter().copied().filter(lost).count();
            let units: usize = (0..loot.len()).filter(lost).map(|i| loot[i]).sum();
            if units < 2 * hazard_count {
                reached = without;
                changed = true;
            } else {
                blocked[hazard] = false;
            }
        }
        if !changed {
            return reached;
        }
    }
}

fn plan_bounty_raid(
    snap: &ExpeditionSnapshot,
    graph: &TileGraph,
    start_node: usize,
    loc: &GameLocalization,
) -> AutoRoutePlan {
    let (quest_targets, required_count, quest_desc) = identify_quest_targets(snap, graph, loc);
    let completed = required_count == 0;
    let mut warnings = Vec::new();

    // Pin the quest objectives and minimum combat hazard set to the same feasible route
    // as SafeMaxProfit. This also handles interchangeable exploration targets.
    let mut mandatory = BTreeSet::new();
    let mut quest_map = HashMap::new();
    if !completed {
        let baseline = plan_safe_max_profit(snap, graph, start_node, loc);
        if !baseline.feasible {
            return empty_plan(
                PlanMode::BountyRaid,
                graph,
                start_node,
                false,
                false,
                baseline.summary,
                baseline.warnings,
            );
        }
        let path: Vec<_> = baseline
            .steps
            .iter()
            .map(|s| graph.index_of[&(s.area_id.clone(), s.tile_index)])
            .collect();
        mandatory = collect_unique_hazards(&path, start_node, graph);
        let visited: HashSet<_> = path.into_iter().collect();
        for t in quest_targets {
            if visited.contains(&t.node) {
                quest_map.insert(t.node, t);
            }
        }
        if quest_map.len() < required_count {
            warnings.push("部分任务目标在当前地图拓扑中无法连通，已仅规划可达目标。".into());
        }
    }

    let is_optional =
        |i: usize| i != start_node && graph.nodes[i].has_combat_hazard() && !mandatory.contains(&i);
    let depth = run_dijkstra(graph, start_node, |v, _| Some(i64::from(is_optional(v))));
    let mut optional: Vec<_> = (0..graph.nodes.len())
        .filter(|&i| is_optional(i) && depth.dist[i] < i64::MAX)
        .collect();

    let mut loot = vec![0; graph.nodes.len()];
    let mut outcomes = vec![CurioOutcome::NONE; graph.nodes.len()];
    for (i, n) in graph.nodes.iter().enumerate() {
        if depth.dist[i] == i64::MAX {
            continue;
        }
        let (out, _) = n.profile.best_interaction(|s| snap.supply_count(s));
        if out.is_actionable() {
            outcomes[i] = out;
            if depth.dist[i] > 0 {
                loot[i] = bounty_loot_units(n);
            }
        }
    }

    // For alternative entrances at equal depth, try closing the one
    // without loot on the hazard tile first.
    optional.sort_by_key(|&i| (std::cmp::Reverse(depth.dist[i]), loot[i]));
    let mut blocked = vec![false; graph.nodes.len()];
    loop {
        let reached = prune_bounty_hazards(graph, start_node, &optional, &mut blocked, &loot);
        let mut targets = Vec::new();
        for (i, &out) in outcomes.iter().enumerate() {
            if !reached[i] {
                continue;
            }
            if let Some(q) = quest_map.get(&i) {
                targets.push(q.clone());
            } else if out.is_actionable() {
                targets.push(TargetSpec {
                    node: i,
                    kind: WaypointKind::Curio,
                    title: String::new(),
                    detail: String::new(),
                    expected_loot: out.loot,
                    routing_weight: out.routing_weight(),
                    recommended_supply: None,
                    recommended_supply_name: None,
                });
            }
        }
        // Make actual gated loot a required stop. Travel distance and expected yield
        // only decide the order and which incidental pickups to include.
        let required = |t: &TargetSpec| quest_map.contains_key(&t.node) || loot[t.node] > 0;
        targets.sort_by_key(|t| (t.kind != WaypointKind::Boss, !required(t)));
        let q = targets.iter().take_while(|t| required(t)).count();
        let paths = bounty_paths(snap, graph, start_node, &blocked, &targets, q);
        let mut best: Option<(AutoRoutePlan, i32)> = None;
        let mut retry = None;
        for path in paths {
            // Try heirloom-first matching. Only force gated pickups if giving
            // them up would invalidate at least one optional hazard.
            let mut candidate = None;
            for gated in [None, Some(loot.as_slice())] {
                let (pruned, alloc) = allocate_and_trim_path(
                    snap,
                    graph,
                    PlanMode::BountyRaid,
                    &path,
                    &quest_map,
                    gated,
                    loc,
                );
                let mut actual = vec![0; graph.nodes.len()];
                for &nid in alloc.chosen_by_node.keys() {
                    actual[nid] = loot[nid];
                }
                if actual
                    .iter()
                    .enumerate()
                    .any(|(i, &units)| reached[i] && units < loot[i])
                {
                    let mut checked = blocked.clone();
                    let available =
                        prune_bounty_hazards(graph, start_node, &optional, &mut checked, &actual);
                    if checked != blocked {
                        let retained: usize = (0..actual.len())
                            .filter(|&i| available[i])
                            .map(|i| actual[i])
                            .sum();
                        if retry.as_ref().is_none_or(|(score, _)| retained > *score) {
                            retry = Some((retained, checked));
                        }
                        continue;
                    }
                }
                candidate = Some((pruned, alloc));
                break;
            }
            let Some((pruned, alloc)) = candidate else {
                continue;
            };
            let (mut plan, rank) = assemble_plan(
                snap,
                graph,
                PlanMode::BountyRaid,
                &pruned,
                alloc,
                &quest_desc,
                warnings.clone(),
                loc,
            );
            plan.completed = completed;
            plan.extra_battles = plan.combat_hazards().saturating_sub(mandatory.len());
            if best.as_ref().is_none_or(|(prev, prev_rank)| {
                rank > *prev_rank || (rank == *prev_rank && plan.total_steps < prev.total_steps)
            }) {
                best = Some((plan, rank));
            }
        }
        if let Some((plan, _)) = best {
            if completed && plan.total_steps == 0 && plan.waypoints.is_empty() {
                return empty_plan(
                    PlanMode::BountyRaid,
                    graph,
                    start_node,
                    true,
                    true,
                    format!("{quest_desc}：已完成，可直接回城"),
                    warnings,
                );
            }
            return plan;
        }
        if let Some((_, reduced)) = retry {
            blocked = reduced;
            continue;
        }
        return empty_plan(
            PlanMode::BountyRaid,
            graph,
            start_node,
            completed,
            false,
            "未能生成赏金攻坚路线。".into(),
            warnings,
        );
    }
}

/// Route through every required pickup and quest objective, keeping a boss last.
fn bounty_paths(
    snap: &ExpeditionSnapshot,
    graph: &TileGraph,
    start_node: usize,
    blocked: &[bool],
    targets: &[TargetSpec],
    q: usize,
) -> Vec<Vec<usize>> {
    let shovels = snap.supply_count("shovel");
    let food = snap.supply_count("food");
    let boss_last = targets
        .first()
        .is_some_and(|t| t.kind == WaypointKind::Boss);
    let points: Vec<_> = std::iter::once(start_node)
        .chain(targets.iter().map(|t| t.node))
        .collect();
    let edge_cost = |v: usize, triggered: bool| {
        if blocked[v] {
            return None;
        }
        let node = &graph.nodes[v];
        Some(profit_step_cost(node.content, shovels, food, triggered))
    };
    let dijks: Vec<_> = points
        .iter()
        .map(|&from| {
            if from == start_node {
                run_dijkstra_hunger_aware(snap, graph, from, edge_cost)
            } else {
                run_dijkstra(graph, from, edge_cost)
            }
        })
        .collect();
    let pair_dist: Vec<Vec<i64>> = dijks
        .iter()
        .map(|d| points.iter().map(|&v| d.dist[v]).collect())
        .collect();
    let m = targets.len();
    let mut orders;
    if q <= 14 {
        let mut subset: Vec<_> = (0..m).collect();
        if m > 14 {
            subset[q..].sort_by_key(|&i| std::cmp::Reverse(targets[i].routing_weight));
            subset.truncate(14);
        }
        orders = solve_exact_joint_quest_profit_dp(
            snap,
            graph,
            q,
            q,
            if boss_last { 1 } else { subset.len() },
            &subset,
            targets,
            &pair_dist,
            &dijks,
            &points,
        );
    } else {
        // Keep every required stop explicit, even if a later insertion or 2-opt
        // reversal changes which stops the shortest paths happen to pass through.
        let mut order: Vec<_> = (usize::from(boss_last)..q).collect();
        two_opt_improve(&mut order, &pair_dist);
        if boss_last {
            order.push(0);
        }
        orders = vec![order];
    }
    if q == 0 {
        orders.push(Vec::new());
    }
    let indices: HashMap<_, _> = targets
        .iter()
        .enumerate()
        .map(|(i, t)| (t.node, i))
        .collect();
    let mut paths = Vec::new();
    for mut order in orders {
        if m > 14 {
            // Materialize required stops covered implicitly by the exact solver.
            let mut seen = HashSet::new();
            order = stitch_node_path(start_node, &order, &points, &dijks)
                .iter()
                .filter_map(|nid| indices.get(nid).copied())
                .filter(|i| seen.insert(*i))
                .collect();
            if boss_last {
                order.retain(|&i| i != 0);
                order.push(0);
            }
            order = insert_profit_stops(order, q, targets, &pair_dist, &dijks, &points, boss_last);
        }
        let path = stitch_node_path(start_node, &order, &points, &dijks);
        if !paths.contains(&path) {
            paths.push(path);
        }
    }
    paths
}

// ============================================================================
// Path Stitching, Backtracking Annotation & Exact Accounting
// ============================================================================

fn stitch_node_path(
    start_node: usize,
    order: &[usize],
    point_nodes: &[usize],
    dijks: &[DijkstraResult],
) -> Vec<usize> {
    let mut full = vec![start_node];
    let mut cur_pt = 0usize;
    for &target_idx in order {
        let next_pt = target_idx + 1;
        if let Some(leg) = dijks[cur_pt].reconstruct_path(point_nodes[cur_pt], point_nodes[next_pt])
        {
            full.extend(leg.into_iter().skip(1));
        }
        cur_pt = next_pt;
    }
    full
}

#[allow(clippy::too_many_arguments)]
fn build_auto_plan_from_path(
    snap: &ExpeditionSnapshot,
    graph: &TileGraph,
    mode: PlanMode,
    node_path: &[usize],
    quest_map: &HashMap<usize, TargetSpec>,
    quest_desc: &str,
    warnings: Vec<String>,
    loc: &GameLocalization,
) -> (AutoRoutePlan, i32) {
    let (path, alloc) = allocate_and_trim_path(snap, graph, mode, node_path, quest_map, None, loc);
    assemble_plan(snap, graph, mode, &path, alloc, quest_desc, warnings, loc)
}

/// Obstacle reservations and large-map insertion can leave stops unassigned.
/// Remove any empty out-and-back segments and the unused tail, then reallocate
/// with the shovels released by trimming. Each retry strictly shortens the path.
fn allocate_and_trim_path(
    snap: &ExpeditionSnapshot,
    graph: &TileGraph,
    mode: PlanMode,
    node_path: &[usize],
    quest_map: &HashMap<usize, TargetSpec>,
    gated_loot: Option<&[usize]>,
    loc: &GameLocalization,
) -> (Vec<usize>, PathInteractionAllocation) {
    let mut path = node_path.to_vec();
    loop {
        let alloc =
            allocate_path_interactions(snap, graph, mode, &path, quest_map, gated_loot, loc);
        if !alloc.has_unassigned_stops || mode == PlanMode::FastestQuest {
            return (path, alloc);
        }
        let mut stops: HashSet<_> = alloc.waypoint_specs.iter().map(|wp| wp.node).collect();
        let mut kept = Vec::with_capacity(path.len());
        let mut segment = HashMap::new();
        let mut last_stop = 0;
        for &nid in &path {
            if let Some(&pos) = segment.get(&nid) {
                for removed in kept.drain(pos + 1..) {
                    segment.remove(&removed);
                }
            } else {
                kept.push(nid);
            }
            if stops.remove(&nid) {
                last_stop = kept.len() - 1;
                segment.clear();
            }
            segment.insert(nid, kept.len() - 1);
        }
        if !quest_map.contains_key(kept.last().unwrap()) {
            kept.truncate(last_stop + 1);
        }
        if kept.len() == path.len() {
            return (path, alloc);
        }
        path = kept;
    }
}

#[allow(clippy::too_many_arguments)]
fn assemble_plan(
    snap: &ExpeditionSnapshot,
    graph: &TileGraph,
    mode: PlanMode,
    node_path: &[usize],
    path_alloc: PathInteractionAllocation,
    quest_desc: &str,
    mut warnings: Vec<String>,
    loc: &GameLocalization,
) -> (AutoRoutePlan, i32) {
    // 1. Annotate tile-level steps with mid-corridor backtracking & turnaround markers
    let mut steps: Vec<PlanStep> = node_path
        .iter()
        .map(|&nid| {
            let n = &graph.nodes[nid];
            PlanStep {
                area_id: n.area_id.clone(),
                tile_index: n.tile_index,
                mx: n.mx,
                my: n.my,
                gx: n.gx,
                gy: n.gy,
                is_room: n.is_room,
                is_backtrack: false,
                is_turnaround: false,
            }
        })
        .collect();

    let (mut cur_corridor, mut entry_room, mut last_dir) = node_path
        .first()
        .map(|&nid| infer_initial_corridor_traversal(snap, &graph.nodes[nid]))
        .unwrap_or((None, None, None));
    let mut backtracking = false;

    for i in 1..node_path.len() {
        let prev = &graph.nodes[node_path[i - 1]];
        let curr = &graph.nodes[node_path[i]];

        if !curr.is_room {
            if prev.is_room && !prev.is_secret {
                // Fresh entry into corridor from a normal room
                cur_corridor = Some(curr.area_id.clone());
                entry_room = Some(prev.area_id.clone());
                last_dir = None;
                backtracking = false;
            } else if prev.is_room && prev.is_secret {
                // Returning from a secret room back into the same corridor tile; preserve state
            } else if prev.area_id == curr.area_id {
                let dir = (curr.tile_index as i32 - prev.tile_index as i32).signum();
                if let Some(ld) = last_dir {
                    if dir != 0 && dir != ld {
                        if !backtracking {
                            // Mark turnaround point at `i - 1` (the deepest tile before reversing)
                            steps[i - 1].is_turnaround = true;
                        }
                        backtracking = true;
                    }
                } else if dir != 0 {
                    last_dir = Some(dir);
                }
            }
            steps[i].is_backtrack = backtracking;
        } else if curr.is_secret {
            // Entering a secret room mid-corridor; keep corridor tracking intact
            steps[i].is_backtrack = false;
        } else {
            // Entering a normal room
            let returned_to_origin = entry_room.as_deref() == Some(curr.area_id.as_str())
                && cur_corridor.as_deref() == Some(prev.area_id.as_str());
            if returned_to_origin && (backtracking || !prev.is_room) {
                if !backtracking {
                    steps[i - 1].is_turnaround = true;
                }
                steps[i].is_backtrack = true;
            }
            cur_corridor = None;
            entry_room = None;
            last_dir = None;
            backtracking = false;
        }
    }

    let cand_by_node: HashMap<usize, &TargetSpec> = path_alloc
        .waypoint_specs
        .iter()
        .map(|c| (c.node, c))
        .collect();
    let mut visited_targets = HashSet::new();
    let mut waypoints = Vec::new();

    for (step_idx, &nid) in node_path.iter().enumerate() {
        if let Some(spec) = cand_by_node.get(&nid)
            && visited_targets.insert(nid)
        {
            let (will_backtrack, return_room) = detect_post_stop_backtrack(&steps, step_idx);
            let planned_curio_action = (spec.kind == WaypointKind::Quest
                || path_alloc.chosen_by_node.contains_key(&nid))
            .then(|| match &spec.recommended_supply {
                Some(supply_id) => PlannedCurioAction::Supply {
                    supply_id: supply_id.clone(),
                },
                None => PlannedCurioAction::Bare,
            });
            waypoints.push(PlanWaypoint {
                order: waypoints.len() + 1,
                step_index: step_idx,
                area_id: steps[step_idx].area_id.clone(),
                tile_index: steps[step_idx].tile_index,
                mx: steps[step_idx].mx,
                my: steps[step_idx].my,
                kind: spec.kind,
                title: spec.title.clone(),
                detail: spec.detail.clone(),
                expected_loot: spec.expected_loot.to_expectation(),
                planned_curio_action,
                recommended_supply: spec.recommended_supply.clone(),
                recommended_supply_name: spec.recommended_supply_name.clone(),
                has_battle: nid != node_path[0] && graph.nodes[nid].content.has_battle(),
                will_backtrack_after: will_backtrack,
                return_room_id: return_room,
            });
        }
    }

    // 2. Count one-time hazards once and simulate hunger on every pass.
    let total_steps = steps.len().saturating_sub(1);
    let corridor_steps = steps.iter().skip(1).filter(|s| !s.is_room).count();
    let backtrack_steps = steps.iter().skip(1).filter(|s| s.is_backtrack).count();
    let turnaround_count = steps.iter().filter(|s| s.is_turnaround).count();
    let rooms_entered = steps.iter().skip(1).filter(|s| s.is_room).count();

    let mut seen_hazard_nodes = HashSet::from([node_path[0]]);
    let mut battles = 0usize;
    let mut obstacles = 0usize;
    let mut traps = 0usize;
    let mut unscouted_traps = 0usize;

    for &nid in node_path.iter().skip(1) {
        if !seen_hazard_nodes.insert(nid) {
            continue;
        }
        let n = &graph.nodes[nid];
        if n.content.has_battle() {
            battles += 1;
        }
        match n.content {
            TileContent::Obstacle => obstacles += 1,
            TileContent::Trap => {
                traps += 1;
                unscouted_traps += usize::from(n.is_unscouted_trap());
            }
            _ => {}
        }
    }

    // Hunger checks persist and may fire again, even on the starting tile on a later pass.
    let hunger = simulate_path_hunger(
        HungerSimState::from_snapshot(snap),
        node_path.iter().map(|&id| {
            let n = &graph.nodes[id];
            (n.area_id.as_str(), n.is_room, n.content)
        }),
    );
    let hunger_checks = hunger.triggered_checks;
    let expected_units = path_alloc.expected_units;
    let curios_collected = path_alloc.chosen_by_node.len();
    let supplies_needed = path_alloc.supplies_needed;

    // Internal travel-vs-detour efficiency rank (strictly internal for candidate ordering)
    let shovels_stock = snap.supply_count("shovel") as usize;
    let food_stock = snap.supply_count("food") as usize;
    let forward_steps = total_steps.saturating_sub(backtrack_steps);
    let step_penalty = (forward_steps as i32) * 4 + (backtrack_steps as i32) * 5;
    let obstacle_penalty = (obstacles.min(shovels_stock) as i32) * 35
        + (obstacles.saturating_sub(shovels_stock) as i32) * 200;
    let covered_hunger = (food_stock / 4).min(hunger_checks);
    let uncovered_hunger = hunger_checks.saturating_sub(covered_hunger);
    let hunger_penalty = (covered_hunger as i32) * 24 + (uncovered_hunger as i32) * 110;
    let route_rank =
        path_alloc.total_routing_weight - step_penalty - obstacle_penalty - hunger_penalty;

    if obstacles > shovels_stock {
        let shovel_label = loc.supply_name("shovel");
        warnings.push(format!(
            "障碍 ×{obstacles}，背包仅 {shovels_stock} {shovel_label}"
        ));
    }
    if hunger_checks * 4 > food_stock {
        let food_label = loc.supply_name("food");
        warnings.push(format!(
            "饥饿 ×{hunger_checks} (需 {} {food_label})，仅剩 {food_stock}",
            hunger_checks * 4
        ));
    }

    let mut summary_parts = vec![
        quest_desc.to_string(),
        format!("{total_steps} 步"),
        format!("{battles} 战"),
    ];
    if unscouted_traps > 0 {
        summary_parts.push(format!("{unscouted_traps} 未侦查陷阱"));
    }
    summary_parts.extend(expected_units.summary_parts());
    if backtrack_steps > 0 {
        summary_parts.push(format!("折返 {backtrack_steps} 步"));
    }
    let summary = summary_parts.join(" · ");

    let start = &steps[0];
    (
        AutoRoutePlan {
            mode,
            mode_name: mode.name_zh().into(),
            mode_tagline: mode.tagline_zh().into(),
            summary,
            completed: false,
            feasible: true,
            start_area: start.area_id.clone(),
            start_tile_index: start.tile_index,
            steps,
            waypoints,
            total_steps,
            corridor_steps,
            backtrack_steps,
            turnaround_count,
            rooms_entered,
            battles,
            extra_battles: 0,
            obstacles,
            traps,
            unscouted_traps,
            hunger_checks,
            buffered_hunger_passes: hunger.suppressed_passes,
            curios_collected,
            expected_loot: expected_units.to_expectation(),
            supplies_needed,
            warnings,
        },
        route_rank,
    )
}

/// Infer corridor origin room and forward index direction (`+1` or `-1`) when planning starts inside a corridor.
fn infer_initial_corridor_traversal(
    snap: &ExpeditionSnapshot,
    start: &TileNode,
) -> (Option<String>, Option<String>, Option<i32>) {
    if start.is_room {
        return (None, None, None);
    }
    let cur_corridor = Some(start.area_id.clone());
    let Some(area) = snap.map.areas.get(&start.area_id) else {
        return (cur_corridor, None, None);
    };

    let end_a = area
        .endpoints
        .as_ref()
        .map(|(a, _)| a.clone())
        .or_else(|| area.tiles.first().and_then(|t| t.door_to.clone()))
        .filter(|s| !s.is_empty() && s != "?");
    let end_b = area
        .endpoints
        .as_ref()
        .map(|(_, b)| b.clone())
        .or_else(|| area.tiles.last().and_then(|t| t.door_to.clone()))
        .filter(|s| !s.is_empty() && s != "?");

    if let Some(last_room) = snap.last_room_id.as_deref() {
        if end_a.as_deref() == Some(last_room) {
            return (cur_corridor, end_a, Some(1));
        }
        if end_b.as_deref() == Some(last_room) {
            return (cur_corridor, end_b, Some(-1));
        }
    }

    if area.reversed {
        return (cur_corridor, end_b, Some(-1));
    }

    if area.tiles.len() >= 2 {
        let first_visited = area
            .tiles
            .first()
            .is_some_and(|t| t.knowledge == Knowledge::Visited);
        let last_visited = area
            .tiles
            .last()
            .is_some_and(|t| t.knowledge == Knowledge::Visited);
        if last_visited && !first_visited {
            return (cur_corridor, end_b, Some(-1));
        }
        if first_visited && !last_visited {
            return (cur_corridor, end_a, Some(1));
        }
    }

    let at_far_end_unflagged_demo =
        snap.is_demo && area.tiles.len() > 1 && start.tile_index + 1 == area.tiles.len();
    if at_far_end_unflagged_demo {
        (cur_corridor, None, None)
    } else {
        (cur_corridor, end_a, Some(1))
    }
}

/// Detect whether the party immediately backtracks mid-corridor to an origin room after `step_idx`.
fn detect_post_stop_backtrack(steps: &[PlanStep], step_idx: usize) -> (bool, Option<String>) {
    let Some(cur) = steps.get(step_idx) else {
        return (false, None);
    };
    let mut scan = step_idx + 1;
    // If stopping inside a secret room, first step exits back onto the corridor tile
    if cur.is_room && cur.area_id.starts_with("sec") && scan < steps.len() {
        scan += 1;
    }
    if scan >= steps.len() || !steps[scan].is_backtrack {
        return (false, None);
    }
    while scan < steps.len() && steps[scan].is_backtrack {
        if steps[scan].is_room {
            return (true, Some(steps[scan].area_id.clone()));
        }
        scan += 1;
    }
    (true, None)
}

fn empty_plan(
    mode: PlanMode,
    graph: &TileGraph,
    start_node: usize,
    completed: bool,
    feasible: bool,
    summary: String,
    warnings: Vec<String>,
) -> AutoRoutePlan {
    let n = &graph.nodes[start_node];
    AutoRoutePlan {
        mode,
        mode_name: mode.name_zh().into(),
        mode_tagline: mode.tagline_zh().into(),
        summary,
        completed,
        feasible,
        start_area: n.area_id.clone(),
        start_tile_index: n.tile_index,
        steps: vec![PlanStep {
            area_id: n.area_id.clone(),
            tile_index: n.tile_index,
            mx: n.mx,
            my: n.my,
            gx: n.gx,
            gy: n.gy,
            is_room: n.is_room,
            is_backtrack: false,
            is_turnaround: false,
        }],
        waypoints: Vec::new(),
        total_steps: 0,
        corridor_steps: 0,
        backtrack_steps: 0,
        turnaround_count: 0,
        rooms_entered: 0,
        battles: 0,
        extra_battles: 0,
        obstacles: 0,
        traps: 0,
        unscouted_traps: 0,
        hunger_checks: 0,
        buffered_hunger_passes: 0,
        curios_collected: 0,
        expected_loot: LootExpectation::default(),
        supplies_needed: Vec::new(),
        warnings,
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::demo::build_demo_expedition;

    #[test]
    fn first_leg_keeps_a_costlier_buffered_prefix_for_a_later_check() {
        let mut snap = build_demo_expedition();
        snap.in_area = "cr_b".into();
        snap.in_tile_index = Some(3);
        snap.hunger_room_buffer = 1;
        let mut graph = TileGraph::from_snapshot(&snap);
        let start = graph.resolve_start_node(&snap).unwrap();
        let id = |area: &str, tile| graph.index_of[&(area.to_owned(), tile)];
        let origin = id("rm_b", 0);
        let other = id("rm_c", 0);
        let turn = id("cr_b", 2);
        let merge = id("cr_d", 1);
        let check = id("cr_d", 2);

        // Both branches meet one step before the check. The longer branch
        // returns to the room we came from, keeping the last buffer charge.
        graph.adj[start] = vec![other, turn];
        graph.adj[other] = vec![merge];
        graph.adj[turn] = vec![origin];
        graph.adj[origin] = vec![merge];
        graph.adj[merge] = vec![check];
        graph.adj[check].clear();
        let paths = run_dijkstra_hunger_aware(&snap, &graph, start, |v, triggered| {
            Some(profit_step_cost(graph.nodes[v].content, 0, 0, triggered))
        });
        assert_eq!(paths.dist[merge], 8);
        assert_eq!(
            paths.reconstruct_path(start, merge),
            Some(vec![start, other, merge])
        );
        assert_eq!(paths.dist[check], 16);
        assert_eq!(
            paths.reconstruct_path(start, check),
            Some(vec![start, turn, origin, merge, check])
        );
    }
}
