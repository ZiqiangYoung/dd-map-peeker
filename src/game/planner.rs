use std::cmp::Ordering;
use std::collections::{BTreeSet, BinaryHeap, HashMap, HashSet, VecDeque};

use serde::{Deserialize, Serialize};

use crate::game::catalog::{CurioRisk, canonical_curio_id};
use crate::game::localization::GameLocalization;
use crate::game::model::{AreaKind, CurioInfo, ExpeditionSnapshot, Knowledge, TileContent};

/// Supported automatic optimal route planning modes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlanMode {
    /// Fastest route from current position to satisfy the quest objective and extract to town.
    FastestQuest,
    /// Strict minimum-battle route from current position to quest completion maximizing safe loot profit.
    SafeMaxProfit,
    /// Each optional battle must unlock one room treasure or two corridor treasures.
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
            Self::FastestQuest => "直奔任务目标，绕开无谓缠斗，达成即回城",
            Self::SafeMaxProfit => "严控零额外战斗，折返净扫安全奇物与密室",
            Self::BountyRaid => "每多打 1 场，至少多拿 1 个房间宝物或 2 个走廊宝物",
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

/// Expected item yield (`item quantity * probability`) grouped into the 4 reward categories.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct LootExpectation {
    /// 祖产 (Heirlooms: busts, portraits, deeds, crests, blueprints).
    pub heirloom: f64,
    /// 财物 (Valuables: gold stacks, gems, trinkets, antiques).
    pub wealth: f64,
    /// 食物 (Food provisions).
    pub food: f64,
    /// 其他 (Other items: torches, firewood, other supplies, The Blood, journal pages).
    pub other: f64,
}

impl LootExpectation {
    pub fn is_empty(&self) -> bool {
        self.heirloom <= 0.0 && self.wealth <= 0.0 && self.food <= 0.0 && self.other <= 0.0
    }

    pub fn total(&self) -> f64 {
        self.heirloom + self.wealth + self.food + self.other
    }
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
    /// Extra avoidable battles beyond the minimum required to complete the quest (always 0 for SafeMaxProfit).
    pub extra_battles: usize,
    pub obstacles: usize,
    pub traps: usize,
    pub hunger_checks: usize,
    pub curios_collected: usize,
    pub expected_loot: LootExpectation,
    pub supplies_needed: Vec<SupplyUsage>,
    pub warnings: Vec<String>,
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
    curio: Option<CurioInfo>,
    encounter_summary: Option<String>,
}

struct TileGraph {
    nodes: Vec<TileNode>,
    adj: Vec<Vec<usize>>,
    index_of: HashMap<(String, usize), usize>,
}

impl TileGraph {
    fn from_snapshot(snap: &ExpeditionSnapshot) -> Self {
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
                    curio: tile.curio.clone(),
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

#[derive(Debug, Clone, Eq, PartialEq)]
struct HeapEntry {
    cost: i64,
    node: usize,
}

impl Ord for HeapEntry {
    fn cmp(&self, other: &Self) -> Ordering {
        other
            .cost
            .cmp(&self.cost)
            .then_with(|| self.node.cmp(&other.node))
    }
}

impl PartialOrd for HeapEntry {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

struct DijkstraResult {
    dist: Vec<i64>,
    prev: Vec<Option<usize>>,
}

impl DijkstraResult {
    fn reconstruct_path(&self, start: usize, target: usize) -> Option<Vec<usize>> {
        if self.dist[target] == i64::MAX {
            return None;
        }
        let mut path = vec![target];
        let mut cur = target;
        while cur != start {
            cur = self.prev[cur]?;
            path.push(cur);
        }
        path.reverse();
        Some(path)
    }
}

fn run_dijkstra<F>(graph: &TileGraph, start: usize, edge_cost: F) -> DijkstraResult
where
    F: Fn(usize, usize) -> Option<i64>,
{
    let n = graph.nodes.len();
    let mut dist = vec![i64::MAX; n];
    let mut prev = vec![None; n];
    let mut heap = BinaryHeap::new();

    dist[start] = 0;
    heap.push(HeapEntry {
        cost: 0,
        node: start,
    });

    while let Some(HeapEntry { cost, node }) = heap.pop() {
        if cost > dist[node] {
            continue;
        }
        for &next in &graph.adj[node] {
            let Some(step_c) = edge_cost(node, next) else {
                continue;
            };
            let next_cost = cost.saturating_add(step_c);
            if next_cost < dist[next] {
                dist[next] = next_cost;
                prev[next] = Some(node);
                heap.push(HeapEntry {
                    cost: next_cost,
                    node: next,
                });
            }
        }
    }

    DijkstraResult { dist, prev }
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
// Mode 1: Fastest Quest Completion & Return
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

fn plan_fastest_quest(
    snap: &ExpeditionSnapshot,
    graph: &TileGraph,
    start_node: usize,
    loc: &GameLocalization,
) -> AutoRoutePlan {
    let (mut candidates, required_count, quest_desc) = identify_quest_targets(snap, graph, loc);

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

    let shovels = snap.supply_count("shovel");
    let food = snap.supply_count("food");
    let mandatory_nodes: HashSet<usize> = candidates.iter().map(|t| t.node).collect();

    // Edge cost for fastest completion:
    // 100 per tile step + moderate penalty for *optional* battles/hazards so
    // clean shortcuts or mid-corridor backtracks that skip fights are naturally preferred.
    let edge_cost = |_u: usize, v: usize| -> Option<i64> {
        let node = &graph.nodes[v];
        let mut cost = 100_i64;
        if node.content.has_battle() && !mandatory_nodes.contains(&v) {
            cost += 550;
        }
        match node.content {
            TileContent::Obstacle => {
                cost += if shovels > 0 { 120 } else { 520 };
            }
            TileContent::Trap => {
                cost += 80;
            }
            TileContent::HungerCheck => {
                cost += if food >= 4 { 100 } else { 360 };
            }
            _ => {}
        }
        Some(cost)
    };

    // Filter out unreachable candidates (defensive against malformed/disconnected maps)
    let start_dijk = run_dijkstra(graph, start_node, edge_cost);
    let mut warnings = Vec::new();
    let total_candidates_before = candidates.len();
    candidates.retain(|t| start_dijk.dist[t.node] < i64::MAX);
    if candidates.len() < total_candidates_before {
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

    let m = candidates.len();
    let mut point_nodes = Vec::with_capacity(m + 1);
    point_nodes.push(start_node);
    for t in &candidates {
        point_nodes.push(t.node);
    }

    // Precompute pairwise shortest paths between start (idx 0) and all candidate targets (1..=m)
    let mut dijks = Vec::with_capacity(m + 1);
    dijks.push(start_dijk);
    for t in &candidates {
        dijks.push(run_dijkstra(graph, t.node, edge_cost));
    }

    let mut pair_dist = vec![vec![i64::MAX; m + 1]; m + 1];
    let mut cover_mask = vec![vec![0_u32; m + 1]; m + 1];
    let mut node_to_target_bit: HashMap<usize, u32> = HashMap::new();
    for (i, t) in candidates.iter().enumerate() {
        if i < 32 {
            node_to_target_bit.insert(t.node, 1_u32 << i);
        }
    }

    for i in 0..=m {
        for j in 0..=m {
            let d = dijks[i].dist[point_nodes[j]];
            pair_dist[i][j] = d;
            if d < i64::MAX
                && m <= 31
                && let Some(path) = dijks[i].reconstruct_path(point_nodes[i], point_nodes[j])
            {
                let mut mask = 0_u32;
                for &nid in &path {
                    if let Some(&bit) = node_to_target_bit.get(&nid) {
                        mask |= bit;
                    }
                }
                cover_mask[i][j] = mask;
            }
        }
    }

    // Solve minimum-cost visiting sequence for at least `effective_required` targets
    let candidate_orders: Vec<Vec<usize>> = if m <= 15 {
        solve_exact_subset_tsp(m, effective_required, &pair_dist, &cover_mask)
    } else {
        vec![solve_heuristic_subset_tsp(
            m,
            effective_required,
            &pair_dist,
            &dijks,
            &point_nodes,
        )]
    };

    // Stitch & evaluate candidate orders with exact one-time hazard deduplication
    let quest_map: HashMap<usize, TargetSpec> =
        candidates.iter().map(|t| (t.node, t.clone())).collect();
    let mut best_plan: Option<(i64, AutoRoutePlan)> = None;
    for order in candidate_orders {
        let stitched = stitch_node_path(start_node, &order, &point_nodes, &dijks);
        let (plan, _) = build_auto_plan_from_path(
            snap,
            graph,
            PlanMode::FastestQuest,
            &stitched,
            &quest_map,
            false,
            None,
            &quest_desc,
            warnings.clone(),
            loc,
        );
        let exact_score = score_fastest_plan(snap, &plan);
        if best_plan
            .as_ref()
            .is_none_or(|(best_s, _)| exact_score < *best_s)
        {
            best_plan = Some((exact_score, plan));
        }
    }

    best_plan
        .map(|(_, mut plan)| {
            let (b_min, _, _, _) =
                compute_min_mandatory_battles(snap, graph, start_node, &candidates, effective_required);
            plan.extra_battles = plan.battles.saturating_sub(b_min);
            plan
        })
        .unwrap_or_else(|| {
            empty_plan(
                PlanMode::FastestQuest,
                graph,
                start_node,
                false,
                false,
                "未能生成任务路线。".into(),
                warnings,
            )
        })
}

fn score_fastest_plan(snap: &ExpeditionSnapshot, plan: &AutoRoutePlan) -> i64 {
    let shovels = snap.supply_count("shovel") as usize;
    let food = snap.supply_count("food") as usize;
    let missing_shovels = plan.obstacles.saturating_sub(shovels);
    let covered_obstacles = plan.obstacles.min(shovels);
    let needed_food = plan.hunger_checks * 4;
    let food_shortage = needed_food.saturating_sub(food) / 4;

    (plan.total_steps as i64) * 100
        + (plan.backtrack_steps as i64) * 8
        + (plan.battles as i64) * 550
        + (covered_obstacles as i64) * 120
        + (missing_shovels as i64) * 520
        + (plan.traps as i64) * 80
        + (plan.hunger_checks as i64) * 100
        + (food_shortage as i64) * 260
}

fn identify_quest_targets(
    snap: &ExpeditionSnapshot,
    graph: &TileGraph,
    loc: &GameLocalization,
) -> (Vec<TargetSpec>, usize, String) {
    let mut targets = Vec::new();

    match snap.quest_type.as_str() {
        "kill_boss" => {
            for (idx, n) in graph.nodes.iter().enumerate() {
                if n.content.is_boss() {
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
                        .and_then(|c| c.recommended_supply.clone());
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
                if n.content.is_boss() {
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
                        .and_then(|c| c.recommended_supply.clone());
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
// Curio Expected Item Yield (`物品数量 * 概率期望`: 祖产 / 财物 / 食物 / 其他) & Exact Supply DP
// ============================================================================

/// Fixed-point expected item counts scaled by 100 (`100` == `1.00` expected item).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct LootUnits {
    /// 祖产 (Heirlooms: busts, portraits, deeds, crests, blueprints).
    heirloom: i32,
    /// 财物 (Valuables: gold stacks, gems, trinkets, antiques).
    wealth: i32,
    /// 食物 (Food provisions).
    food: i32,
    /// 其他 (Other items: torches, firewood, other supplies, The Blood, journal pages).
    other: i32,
}

impl LootUnits {
    const ZERO: Self = Self {
        heirloom: 0,
        wealth: 0,
        food: 0,
        other: 0,
    };

    const fn new(heirloom: i32, wealth: i32, food: i32, other: i32) -> Self {
        Self {
            heirloom,
            wealth,
            food,
            other,
        }
    }

    const fn heirlooms(x100: i32) -> Self {
        Self::new(x100, 0, 0, 0)
    }

    const fn wealth(x100: i32) -> Self {
        Self::new(0, x100, 0, 0)
    }

    const fn food(x100: i32) -> Self {
        Self::new(0, 0, x100, 0)
    }

    const fn other(x100: i32) -> Self {
        Self::new(0, 0, 0, x100)
    }

    /// Standard master loot table (`Table A`: `C:50, H:48, G:38, S:28, J:2`, total 166)
    /// decomposed into exact expected hundredths summing to `draws_x100`.
    const fn any_loot(draws_x100: i32) -> Self {
        let heirloom = (draws_x100 * 29 + 50) / 100;
        let wealth = (draws_x100 * 53 + 50) / 100;
        let food = (draws_x100 * 7 + 50) / 100;
        let other = draws_x100 - heirloom - wealth - food;
        Self::new(heirloom, wealth, food, other)
    }

    /// Equal 50/50 Heirloom + Gold/Gem loot pool (`draws_x100` total expected items).
    const fn heirloom_and_wealth(draws_x100: i32) -> Self {
        let heirloom = draws_x100 / 2;
        let wealth = draws_x100 - heirloom;
        Self::new(heirloom, wealth, 0, 0)
    }

    fn is_zero(self) -> bool {
        self.heirloom <= 0 && self.wealth <= 0 && self.food <= 0 && self.other <= 0
    }

    fn total_hundredths(self) -> i32 {
        self.heirloom + self.wealth + self.food + self.other
    }

    fn add(self, rhs: Self) -> Self {
        Self {
            heirloom: self.heirloom + rhs.heirloom,
            wealth: self.wealth + rhs.wealth,
            food: self.food + rhs.food,
            other: self.other + rhs.other,
        }
    }

    fn to_expectation(self) -> LootExpectation {
        LootExpectation {
            heirloom: f64::from(self.heirloom) / 100.0,
            wealth: f64::from(self.wealth) / 100.0,
            food: f64::from(self.food) / 100.0,
            other: f64::from(self.other) / 100.0,
        }
    }

    fn format_hundredths(v: i32) -> String {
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
        for (label, val) in [
            ("祖产", self.heirloom),
            ("财物", self.wealth),
            ("食物", self.food),
            ("其他", self.other),
        ] {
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
    /// True for safe non-item tactical benefits (stress relief, HP heal, quirk purge, buffs, light).
    has_utility: bool,
    /// True for unlocking a Secret Room Ancient Artifact (`secret_stash`) with `skeleton_key`.
    is_secret_key: bool,
}

impl CurioOutcome {
    const NONE: Self = Self {
        loot: LootUnits::ZERO,
        has_utility: false,
        is_secret_key: false,
    };

    const fn items(loot: LootUnits) -> Self {
        Self {
            loot,
            has_utility: false,
            is_secret_key: false,
        }
    }

    const fn secret_key_items(loot: LootUnits) -> Self {
        Self {
            loot,
            has_utility: false,
            is_secret_key: true,
        }
    }

    const fn items_and_util(loot: LootUnits) -> Self {
        Self {
            loot,
            has_utility: true,
            is_secret_key: false,
        }
    }

    const fn util() -> Self {
        Self {
            loot: LootUnits::ZERO,
            has_utility: true,
            is_secret_key: false,
        }
    }

    fn is_actionable(self) -> bool {
        !self.loot.is_zero() || self.has_utility
    }

    /// Internal pathfinding attraction weight used solely to trade off optional detours against
    /// tile distance and corridor hazards (never exposed as monetary profit).
    fn routing_weight(self) -> i32 {
        let item_w = (self.loot.heirloom * 12) / 10
            + self.loot.wealth
            + self.loot.food
            + self.loot.other
            + if self.is_secret_key { 120 } else { 0 };
        if item_w > 0 {
            item_w
        } else if self.has_utility {
            24
        } else {
            0
        }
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

    fn max_routing_weight(&self) -> i32 {
        self.bare
            .routing_weight()
            .max(self.rec.map_or(0, |(_, o)| o.routing_weight()))
            .max(self.alt.map_or(0, |(_, o)| o.routing_weight()))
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

    fn best_interaction(&self, stock: impl Fn(&str) -> i32) -> (CurioOutcome, Option<&'static str>) {
        let rank_of = |out: CurioOutcome, uses_supply: bool| {
            let pure_util_upgrade = uses_supply && out.loot.is_zero() && out.has_utility;
            (
                out.is_secret_key,
                out.loot.total_hundredths(),
                out.loot.heirloom,
                out.loot.wealth,
                out.loot.food,
                out.loot.other,
                pure_util_upgrade,
                out.has_utility,
            )
        };

        let mut best_out = self.bare;
        let mut best_rank = rank_of(self.bare, false);
        let mut best_sup = None;

        for (id, out) in [self.rec, self.alt].into_iter().flatten() {
            if stock(id) <= 0 || !out.is_actionable() {
                continue;
            }
            let cand_rank = rank_of(out, true);
            // Allow `holy_fountain`-style explicit recommended cleanse when in stock
            let overrides_bare_fountain = best_sup.is_none()
                && out.loot.is_zero()
                && out.has_utility
                && self.bare.has_utility;
            if cand_rank > best_rank || overrides_bare_fountain {
                best_rank = cand_rank;
                best_out = out;
                best_sup = Some(id);
            }
        }
        (best_out, best_sup)
    }
}

fn curio_yield_profile(node: &TileNode, include_quest_pickup: bool) -> CurioYieldProfile {
    if node.content == TileContent::SecretTreasure {
        return CurioYieldProfile {
            // Bare: 100% Any Loot x2; Skeleton Key: 100% 3x Puzzling Trapezohedrons / Collector Heads
            bare: CurioOutcome::items(LootUnits::any_loot(200)),
            rec: Some((
                "skeleton_key",
                CurioOutcome::secret_key_items(LootUnits::wealth(300)),
            )),
            alt: None,
            is_treasure: true,
        };
    }

    let Some(curio) = &node.curio else {
        if node.content == TileContent::BattleAndTreasure {
            return CurioYieldProfile {
                // Room treasure chest: 75% Any Loot x2
                bare: CurioOutcome::items(LootUnits::any_loot(150)),
                rec: None,
                alt: None,
                is_treasure: true,
            };
        }
        if include_quest_pickup && node.content.is_quest_content() {
            return CurioYieldProfile {
                bare: CurioOutcome::util(),
                rec: None,
                alt: None,
                is_treasure: false,
            };
        }
        return CurioYieldProfile::EMPTY;
    };

    if curio.is_quest {
        return CurioYieldProfile {
            bare: if include_quest_pickup && curio.recommended_supply.is_none() {
                CurioOutcome::util()
            } else {
                CurioOutcome::NONE
            },
            rec: None,
            alt: None,
            is_treasure: false,
        };
    }

    let is_battle_treasure = node.content == TileContent::BattleAndTreasure;
    let mut profile = match curio.id.as_deref().map(canonical_curio_id) {
        Some("secret_stash") => CurioYieldProfile {
            bare: CurioOutcome::items(LootUnits::any_loot(200)),
            rec: Some((
                "skeleton_key",
                CurioOutcome::secret_key_items(LootUnits::wealth(300)),
            )),
            alt: None,
            is_treasure: true,
        },
        // Treasure chests, cabinets & containers (exact draws * probability)
        Some("heirloom_chest") => CurioYieldProfile {
            // Bare: 75% Any Loot x2 (12.5% Bleed, 12.5% Blight); Key: 100% Heirlooms x3; Antivenom: 100% Heirlooms x2
            bare: CurioOutcome::items(LootUnits::any_loot(150)),
            rec: Some(("skeleton_key", CurioOutcome::items(LootUnits::heirlooms(300)))),
            alt: Some(("antivenom", CurioOutcome::items(LootUnits::heirlooms(200)))),
            is_treasure: true,
        },
        Some("locked_display_cabinet") => CurioYieldProfile {
            // Bare: 100% trapped (0% loot); Key: 100% Gold/Heirlooms x2.5; Shovel: 100% Gold/Heirlooms x1.5
            bare: CurioOutcome::NONE,
            rec: Some((
                "skeleton_key",
                CurioOutcome::items(LootUnits::heirloom_and_wealth(250)),
            )),
            alt: Some((
                "shovel",
                CurioOutcome::items(LootUnits::heirloom_and_wealth(150)),
            )),
            is_treasure: true,
        },
        Some("locked_sarcophagus") => CurioYieldProfile {
            // Bare: 100% trapped (0% loot); Key: 100% Gold/Heirlooms x2; Shovel: 100% Gold/Heirlooms x1
            bare: CurioOutcome::NONE,
            rec: Some((
                "skeleton_key",
                CurioOutcome::items(LootUnits::heirloom_and_wealth(200)),
            )),
            alt: Some((
                "shovel",
                CurioOutcome::items(LootUnits::heirloom_and_wealth(100)),
            )),
            is_treasure: true,
        },
        Some("locked_strongbox") => CurioYieldProfile {
            // Bare: 50% Gold/Gems x2; Key: 100% Gold/Gems x2.5; Shovel: ~75% Gold/Gems x2
            bare: CurioOutcome::items(LootUnits::wealth(100)),
            rec: Some(("skeleton_key", CurioOutcome::items(LootUnits::wealth(250)))),
            alt: Some(("shovel", CurioOutcome::items(LootUnits::wealth(150)))),
            is_treasure: true,
        },
        Some("unlocked_strongbox") => CurioYieldProfile {
            // Bare: 75% Any Loot x2
            bare: CurioOutcome::items(LootUnits::any_loot(150)),
            rec: None,
            alt: None,
            is_treasure: true,
        },
        Some("cc_treasure_chest") => CurioYieldProfile {
            // Bare: 75% Any Loot x2; Key: 100% Any Loot x3; Shovel: 100% Any Loot x2
            bare: CurioOutcome::items(LootUnits::any_loot(150)),
            rec: Some(("skeleton_key", CurioOutcome::items(LootUnits::any_loot(300)))),
            alt: Some(("shovel", CurioOutcome::items(LootUnits::any_loot(200)))),
            is_treasure: true,
        },
        Some("lost_luggage") => CurioYieldProfile {
            // Bare: 50% Any Loot x1.5; Key / Antivenom: 100% Any Loot x3
            bare: CurioOutcome::items(LootUnits::any_loot(75)),
            rec: Some(("skeleton_key", CurioOutcome::items(LootUnits::any_loot(300)))),
            alt: Some(("antivenom", CurioOutcome::items(LootUnits::any_loot(300)))),
            is_treasure: true,
        },
        Some("shallow_grave") => CurioYieldProfile {
            // Bare: 50% Blight / 50% Disease; Shovel: 100% Gems/Heirlooms x3
            bare: CurioOutcome::NONE,
            rec: Some((
                "shovel",
                CurioOutcome::items(LootUnits::heirloom_and_wealth(300)),
            )),
            alt: None,
            is_treasure: true,
        },
        Some("barnacle_crusted_chest") => CurioYieldProfile {
            // Shovel: 100% Any Loot x3
            bare: CurioOutcome::NONE,
            rec: Some(("shovel", CurioOutcome::items(LootUnits::any_loot(300)))),
            alt: None,
            is_treasure: true,
        },
        Some("giant_oyster") => CurioYieldProfile {
            // Shovel: 100% Gold/Trinkets x2; Dog Treats: +25 DODGE buff
            bare: CurioOutcome::NONE,
            rec: Some(("shovel", CurioOutcome::items(LootUnits::wealth(200)))),
            alt: Some(("dog_treats", CurioOutcome::util())),
            is_treasure: true,
        },
        Some("giant_fish_carcass") => CurioYieldProfile {
            // Medicinal Herbs: 100% Gems/Trinkets x2 + Gold x1 + Supplies x2
            bare: CurioOutcome::NONE,
            rec: Some((
                "medicinal_herbs",
                CurioOutcome::items(LootUnits::new(0, 300, 80, 120)),
            )),
            alt: None,
            is_treasure: true,
        },
        // Corridor & Room Safe / Cleansed Loot Curios
        Some("ancestors_knapsack") => CurioYieldProfile {
            // 100% Ancestral Trinket x1 + Gold/Gems x2
            bare: CurioOutcome::items(LootUnits::wealth(300)),
            rec: None,
            alt: None,
            is_treasure: false,
        },
        Some("discarded_pack") => CurioYieldProfile {
            // 60% (Supplies x1 + Gold/Gems x2), 20% Scouting, 20% Nothing
            bare: CurioOutcome::items(LootUnits::new(0, 120, 24, 36)),
            rec: None,
            alt: None,
            is_treasure: false,
        },
        Some("ancient_coffin") => CurioYieldProfile {
            // 50% Gold/Heirlooms x2, 16.7% Positive Quirk, 33.3% Nothing
            bare: CurioOutcome::items(LootUnits::heirloom_and_wealth(100)),
            rec: None,
            alt: None,
            is_treasure: false,
        },
        Some("decorative_urn") => CurioYieldProfile {
            // Holy Water: 100% Gems/Trinket x1 + Gems x2
            bare: CurioOutcome::NONE,
            rec: Some(("holy_water", CurioOutcome::items(LootUnits::wealth(300)))),
            alt: None,
            is_treasure: false,
        },
        Some("old_tree") => CurioYieldProfile {
            // Antivenom: 100% Any Loot x3
            bare: CurioOutcome::NONE,
            rec: Some(("antivenom", CurioOutcome::items(LootUnits::any_loot(300)))),
            alt: None,
            is_treasure: false,
        },
        Some("cc_hive") => CurioYieldProfile {
            // Torch: 100% Any Loot x2 + 50% The Blood x1
            bare: CurioOutcome::NONE,
            rec: Some((
                "torch",
                CurioOutcome::items(LootUnits::new(58, 106, 14, 72)),
            )),
            alt: None,
            is_treasure: false,
        },
        Some("iron_maiden") => CurioYieldProfile {
            // Medicinal Herbs: 100% Any Loot x2
            bare: CurioOutcome::NONE,
            rec: Some((
                "medicinal_herbs",
                CurioOutcome::items(LootUnits::any_loot(200)),
            )),
            alt: None,
            is_treasure: false,
        },
        Some("mummified_remains") => CurioYieldProfile {
            // Bandage: 100% Gold/Trinkets x2
            bare: CurioOutcome::NONE,
            rec: Some(("bandage", CurioOutcome::items(LootUnits::wealth(200)))),
            alt: None,
            is_treasure: false,
        },
        Some("knife_rack") => CurioYieldProfile {
            // Bandage: 100% Gold/Gems/Food x1.5
            bare: CurioOutcome::NONE,
            rec: Some(("bandage", CurioOutcome::items(LootUnits::new(0, 100, 50, 0)))),
            alt: None,
            is_treasure: false,
        },
        Some("cc_bone_pile") => CurioYieldProfile {
            // Bandage: 100% Any Loot x2
            bare: CurioOutcome::NONE,
            rec: Some(("bandage", CurioOutcome::items(LootUnits::any_loot(200)))),
            alt: None,
            is_treasure: false,
        },
        Some("cosmic_spiderweb") => CurioYieldProfile {
            // Bandage: 100% Gold/Gems/Trinket x1.5
            bare: CurioOutcome::NONE,
            rec: Some(("bandage", CurioOutcome::items(LootUnits::wealth(150)))),
            alt: None,
            is_treasure: false,
        },
        Some("pile_of_bones") => CurioYieldProfile {
            // Holy Water: 100% Any Loot x2
            bare: CurioOutcome::NONE,
            rec: Some(("holy_water", CurioOutcome::items(LootUnits::any_loot(200)))),
            alt: None,
            is_treasure: false,
        },
        Some("cc_bloodflower") => CurioYieldProfile {
            // Shovel: 100% Heirlooms x2 + Any Loot x1 (do NOT use Holy Water: +15 stress!)
            bare: CurioOutcome::NONE,
            rec: Some((
                "shovel",
                CurioOutcome::items(LootUnits::new(229, 53, 7, 11)),
            )),
            alt: None,
            is_treasure: false,
        },
        Some("cc_hammer_game") => CurioYieldProfile {
            // Shovel: 100% Heirlooms x3
            bare: CurioOutcome::NONE,
            rec: Some(("shovel", CurioOutcome::items(LootUnits::heirlooms(300)))),
            alt: None,
            is_treasure: false,
        },
        Some("cc_shrew_elder") => CurioYieldProfile {
            // The Blood: 100% Trinkets/Gems x2.5
            bare: CurioOutcome::NONE,
            rec: Some(("the_blood", CurioOutcome::items(LootUnits::wealth(250)))),
            alt: None,
            is_treasure: false,
        },
        Some("cc_shrew_hooded") => CurioYieldProfile {
            // The Blood: 100% Any Loot x2
            bare: CurioOutcome::NONE,
            rec: Some(("the_blood", CurioOutcome::items(LootUnits::any_loot(200)))),
            alt: None,
            is_treasure: false,
        },
        Some("alchemy_table") => CurioYieldProfile {
            // Medicinal Herbs: 100% Gold/Gems x2; Torch: Light to 100
            bare: CurioOutcome::NONE,
            rec: Some((
                "medicinal_herbs",
                CurioOutcome::items(LootUnits::wealth(200)),
            )),
            alt: Some(("torch", CurioOutcome::util())),
            is_treasure: false,
        },
        Some("cc_wine_crate") => CurioYieldProfile {
            // Shovel: 100% Firewood x1; Antivenom: -30 Stress
            bare: CurioOutcome::NONE,
            rec: Some(("shovel", CurioOutcome::items(LootUnits::other(100)))),
            alt: Some(("antivenom", CurioOutcome::util())),
            is_treasure: false,
        },
        Some("dinner_cart") => CurioYieldProfile {
            // Medicinal Herbs: 100% Food x3 + Gold/Trinket x1
            bare: CurioOutcome::NONE,
            rec: Some((
                "medicinal_herbs",
                CurioOutcome::items(LootUnits::new(0, 100, 300, 0)),
            )),
            alt: None,
            is_treasure: false,
        },
        Some("cc_food_cart") | Some("makeshift_dining_table") => CurioYieldProfile {
            // Medicinal Herbs: 100% Food x2 + Gold/Supplies x1
            bare: CurioOutcome::NONE,
            rec: Some((
                "medicinal_herbs",
                CurioOutcome::items(LootUnits::new(0, 50, 220, 30)),
            )),
            alt: None,
            is_treasure: false,
        },
        Some("beast_carcass") => CurioYieldProfile {
            // Medicinal Herbs: 100% Food x2
            bare: CurioOutcome::NONE,
            rec: Some(("medicinal_herbs", CurioOutcome::items(LootUnits::food(200)))),
            alt: None,
            is_treasure: false,
        },
        Some("crate") => CurioYieldProfile {
            // Bare: 75% Heirlooms x1, 25% Nothing
            bare: CurioOutcome::items(LootUnits::heirlooms(75)),
            rec: None,
            alt: None,
            is_treasure: false,
        },
        Some("sack") => CurioYieldProfile {
            // Bare: 75% Gold x1, 25% Nothing
            bare: CurioOutcome::items(LootUnits::wealth(75)),
            rec: None,
            alt: None,
            is_treasure: false,
        },
        Some("sconce") => CurioYieldProfile {
            // Bare: 100% Torch x1
            bare: CurioOutcome::items(LootUnits::other(100)),
            rec: None,
            alt: None,
            is_treasure: false,
        },
        // Non-item tactical utility curios (stress relief, healing, quirk purge, buffs -> 0 items)
        Some("holy_fountain") => CurioYieldProfile {
            // Bare: 50% Gold/Gems x2 + 50% Heal/Stress-10; Holy Water: 100% Heal 12 + Stress-20 + Cure
            bare: CurioOutcome::items_and_util(LootUnits::wealth(100)),
            rec: Some(("holy_water", CurioOutcome::util())),
            alt: None,
            is_treasure: false,
        },
        Some("eerie_coral") | Some("moonshine_barrel") => CurioYieldProfile {
            bare: CurioOutcome::NONE,
            rec: Some(("medicinal_herbs", CurioOutcome::util())),
            alt: None,
            is_treasure: false,
        },
        Some("eldritch_altar")
        | Some("troubling_effigy")
        | Some("confession_booth")
        | Some("cc_damned_fountain")
        | Some("fish_idol") => CurioYieldProfile {
            bare: CurioOutcome::NONE,
            rec: Some(("holy_water", CurioOutcome::util())),
            alt: None,
            is_treasure: false,
        },
        Some("pile_of_scrolls") | Some("cc_egg_cluster") => CurioYieldProfile {
            bare: CurioOutcome::NONE,
            rec: Some(("torch", CurioOutcome::util())),
            alt: None,
            is_treasure: false,
        },
        Some("pristine_fountain") | Some("altar_of_light") => CurioYieldProfile {
            bare: CurioOutcome::util(),
            rec: Some(("holy_water", CurioOutcome::util())),
            alt: None,
            is_treasure: false,
        },
        Some("brackish_tidepool") => CurioYieldProfile {
            bare: CurioOutcome::NONE,
            rec: Some(("antivenom", CurioOutcome::util())),
            alt: None,
            is_treasure: false,
        },
        Some("skull_altar") | Some("ships_figurehead") | Some("suit_of_armor") => {
            CurioYieldProfile {
                bare: CurioOutcome::util(),
                rec: None,
                alt: None,
                is_treasure: false,
            }
        }
        // Explicit danger / negative-EV gamble curios: never worth detouring
        Some("shamblers_altar")
        | Some("sacrificial_stone")
        | Some("stack_of_books")
        | Some("bookshelf")
        | Some("occult_scrawlings")
        | Some("sarcophagus")
        | Some("travellers_tent")
        | Some("bas_relief") => CurioYieldProfile::EMPTY,
        // Unknown curio fallback: conservative
        _ => {
            if curio.risk == CurioRisk::Safe {
                CurioYieldProfile {
                    bare: CurioOutcome::items(LootUnits::any_loot(100)),
                    rec: None,
                    alt: None,
                    is_treasure: false,
                }
            } else {
                CurioYieldProfile::EMPTY
            }
        }
    };
    if is_battle_treasure {
        profile.is_treasure = true;
    }
    profile
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord)]
struct RewardScore {
    bounty_gated: i64,
    secret_key: i64,
    loot_total: i64,
    heirloom: i64,
    wealth: i64,
    food: i64,
    other: i64,
    utility: i64,
    tie_break: i64,
}

impl RewardScore {
    const ZERO: Self = Self {
        bounty_gated: 0,
        secret_key: 0,
        loot_total: 0,
        heirloom: 0,
        wealth: 0,
        food: 0,
        other: 0,
        utility: 0,
        tie_break: 0,
    };

    fn has_positive_gain(self) -> bool {
        (
            self.bounty_gated,
            self.secret_key,
            self.loot_total,
            self.heirloom,
            self.wealth,
            self.food,
            self.other,
            self.utility,
        ) > (0, 0, 0, 0, 0, 0, 0, 0)
    }

    fn add(self, rhs: Self) -> Self {
        Self {
            bounty_gated: self.bounty_gated + rhs.bounty_gated,
            secret_key: self.secret_key + rhs.secret_key,
            loot_total: self.loot_total + rhs.loot_total,
            heirloom: self.heirloom + rhs.heirloom,
            wealth: self.wealth + rhs.wealth,
            food: self.food + rhs.food,
            other: self.other + rhs.other,
            utility: self.utility + rhs.utility,
            tie_break: self.tie_break + rhs.tie_break,
        }
    }

    fn neg(self) -> Self {
        Self {
            bounty_gated: -self.bounty_gated,
            secret_key: -self.secret_key,
            loot_total: -self.loot_total,
            heirloom: -self.heirloom,
            wealth: -self.wealth,
            food: -self.food,
            other: -self.other,
            utility: -self.utility,
            tie_break: -self.tie_break,
        }
    }
}

struct SupplyDpItem {
    node: usize,
    prof: CurioYieldProfile,
    gated_flag: bool,
}

#[derive(Clone)]
struct ResidualEdge {
    to: usize,
    rev: usize,
    rem_cap: i32,
    weight: RewardScore,
    supply_id: Option<&'static str>,
}

/// Exact augmenting-path dynamic programming solver on the totally unimodular item-to-supply
/// bipartite network. Globally maximizes expected item yield prioritizing:
///   1. Battle-justifying gated material loot (in BountyRaid)
///   2. Secret Room Ancient Artifact key unlock
///   3. Expected total item drops, tie-broken by 祖产 -> 财物 -> 食物 -> 其他
///   4. Non-item tactical utility cleanses (stress heal, quirk purge, buffs)
fn solve_supply_allocation_dp(
    graph: &TileGraph,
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

        let node = &graph.nodes[item.node];
        let base = item.prof.bare;
        let base_gated = if item.gated_flag && base.is_actionable() {
            bounty_loot_units(node, None) as i64
        } else {
            0
        };

        let mut added_sup: Option<&'static str> = None;
        for (is_rec, opt) in [(true, item.prof.rec), (false, item.prof.alt)] {
            let Some((sup_id, out)) = opt else {
                continue;
            };
            if added_sup == Some(sup_id) {
                continue;
            }
            added_sup = Some(sup_id);

            let opt_gated = if item.gated_flag && out.is_actionable() {
                bounty_loot_units(node, Some(sup_id)) as i64
            } else {
                0
            };
            let is_pure_util_upgrade = out.loot.is_zero() && out.has_utility;
            let delta = if is_pure_util_upgrade {
                RewardScore {
                    bounty_gated: opt_gated - base_gated,
                    secret_key: 0,
                    loot_total: 0,
                    heirloom: 0,
                    wealth: 0,
                    food: 0,
                    other: 0,
                    utility: 1,
                    tie_break: ((k - i) * 2 + usize::from(is_rec)) as i64,
                }
            } else {
                RewardScore {
                    bounty_gated: opt_gated - base_gated,
                    secret_key: i64::from(out.is_secret_key) - i64::from(base.is_secret_key),
                    loot_total: out.loot.total_hundredths() as i64
                        - base.loot.total_hundredths() as i64,
                    heirloom: out.loot.heirloom as i64 - base.loot.heirloom as i64,
                    wealth: out.loot.wealth as i64 - base.loot.wealth as i64,
                    food: out.loot.food as i64 - base.loot.food as i64,
                    other: out.loot.other as i64 - base.loot.other as i64,
                    utility: i64::from(out.has_utility) - i64::from(base.has_utility),
                    tie_break: ((k - i) * 2 + usize::from(is_rec)) as i64,
                }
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
    curios_collected: usize,
    supplies_needed: Vec<SupplyUsage>,
    skipped_on_path: usize,
    chosen_by_node: HashMap<usize, (CurioOutcome, Option<&'static str>)>,
}

/// Allocate inventory supplies optimally across all obstacles, quest curios, and interactive
/// curios along `node_path`, computing exact supply demands, expected item yields, and waypoint details.
#[allow(clippy::too_many_arguments)]
fn allocate_path_interactions(
    snap: &ExpeditionSnapshot,
    graph: &TileGraph,
    mode: PlanMode,
    node_path: &[usize],
    quest_map: &HashMap<usize, TargetSpec>,
    include_quest_pickup: bool,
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
        let node = &graph.nodes[nid];
        let is_quest_curio =
            quest_map.contains_key(&nid) || node.curio.as_ref().is_some_and(|c| c.is_quest);
        if is_quest_curio
            && let Some(req_sup) = node
                .curio
                .as_ref()
                .filter(|c| c.is_quest)
                .and_then(|c| c.recommended_supply.as_deref())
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
        let prof = curio_yield_profile(&graph.nodes[nid], include_quest_pickup);
        if prof.has_any_action() {
            let gated_flag = gated_loot.is_some_and(|g| g.get(nid).copied().unwrap_or(0) > 0);
            dp_items.push(SupplyDpItem {
                node: nid,
                prof,
                gated_flag,
            });
        }
    }

    let assigned_supplies = solve_supply_allocation_dp(graph, &dp_items, &remaining_supplies);

    let mut chosen_by_node: HashMap<usize, (CurioOutcome, Option<&'static str>)> = HashMap::new();
    let mut prof_by_node: HashMap<usize, CurioYieldProfile> = HashMap::new();
    let mut expected_units = LootUnits::ZERO;
    let mut total_routing_weight = 0_i32;
    let mut curios_collected = 0usize;
    let mut skipped_on_path = 0usize;

    for (item, assigned) in dp_items.iter().zip(assigned_supplies.into_iter()) {
        let out = item.prof.outcome_for(assigned);

        if let Some(sup_id) = assigned {
            *supply_demand.entry(sup_id.to_string()).or_insert(0) += 1;
        } else if let Some((rec_sup, _)) = item.prof.rec {
            // Backpack had 0 remaining compatible supplies for this item on the path;
            // count its primary recommended supply toward total route supply demand.
            *supply_demand.entry(rec_sup.to_string()).or_insert(0) += 1;
        }

        if out.is_actionable() {
            expected_units = expected_units.add(out.loot);
            total_routing_weight += out.routing_weight();
            curios_collected += 1;
            chosen_by_node.insert(item.node, (out, assigned));
            prof_by_node.insert(item.node, item.prof);
        } else if item.prof.rec.is_some() || item.prof.alt.is_some() {
            skipped_on_path += 1;
        }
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
        } else if mode != PlanMode::FastestQuest
            && let Some(&(out, chosen_supply)) = chosen_by_node.get(&nid)
        {
            let prof = prof_by_node[&nid];
            let kind = if node.content == TileContent::SecretTreasure || node.is_secret {
                WaypointKind::SecretTreasure
            } else if node.curio.as_ref().is_some_and(|c| c.is_quest)
                || node.content.is_quest_content()
            {
                WaypointKind::Quest
            } else if prof.is_treasure {
                WaypointKind::Treasure
            } else {
                WaypointKind::Curio
            };

            let title = node
                .curio
                .as_ref()
                .map(|c| c.name.clone())
                .unwrap_or_else(|| node.content.label_zh().into());

            let detail = if let Some(sup) = chosen_supply {
                format!("用{}", loc.supply_name(sup))
            } else if node.curio.as_ref().is_some_and(|c| c.is_quest) {
                "任务拾取".into()
            } else if node.content == TileContent::BattleAndTreasure && node.curio.is_none() {
                "宝库战利品".into()
            } else {
                "徒手".into()
            };

            waypoint_specs.push(TargetSpec {
                node: nid,
                kind,
                title,
                detail,
                expected_loot: out.loot,
                routing_weight: out.routing_weight(),
                recommended_supply: chosen_supply.map(str::to_string),
                recommended_supply_name: chosen_supply.map(|s| loc.supply_name(s)),
            });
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
        curios_collected,
        supplies_needed,
        skipped_on_path,
        chosen_by_node,
    }
}

// ============================================================================
// Mode 2: Combat-Avoidance Safe Scavenging Route
// ============================================================================

const BATTLE_AVOID_WEIGHT: i64 = 1_000_000;

fn plan_safe_max_profit(
    snap: &ExpeditionSnapshot,
    graph: &TileGraph,
    start_node: usize,
    loc: &GameLocalization,
) -> AutoRoutePlan {
    let (quest_targets, required_count, quest_desc) = identify_quest_targets(snap, graph, loc);

    // If the quest is already completed, plan a strictly 0-battle sweep before returning.
    if required_count == 0 {
        return plan_post_quest_safe_profit(snap, graph, start_node, &quest_desc, loc);
    }

    let shovels = snap.supply_count("shovel");
    let food = snap.supply_count("food");

    // Stage 1: Minimize total battles required to complete the quest (strict combat avoidance).
    let battle_first_cost = |_u: usize, v: usize| -> Option<i64> {
        let node = &graph.nodes[v];
        let mut cost = 4_i64;
        if v != start_node && node.content.has_battle() {
            cost += BATTLE_AVOID_WEIGHT;
        }
        match node.content {
            TileContent::Trap => cost += 12,
            TileContent::HungerCheck => cost += if food >= 4 { 24 } else { 110 },
            TileContent::Obstacle => cost += if shovels > 0 { 35 } else { 200 },
            _ => {}
        }
        Some(cost)
    };

    let start_bf_dijk = run_dijkstra(graph, start_node, battle_first_cost);
    let mut warnings = Vec::new();
    let total_quest_before = quest_targets.len();
    let reachable_quests: Vec<TargetSpec> = quest_targets
        .into_iter()
        .filter(|t| start_bf_dijk.dist[t.node] < i64::MAX)
        .collect();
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

    let q = reachable_quests.len();
    let mut q_points = Vec::with_capacity(q + 1);
    q_points.push(start_node);
    for t in &reachable_quests {
        q_points.push(t.node);
    }

    let mut q_dijks = Vec::with_capacity(q + 1);
    q_dijks.push(start_bf_dijk);
    for t in &reachable_quests {
        q_dijks.push(run_dijkstra(graph, t.node, battle_first_cost));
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

    let mut b_min = usize::MAX;
    let mut backbone_battle_sets: Vec<BTreeSet<usize>> = Vec::new();
    let mut seen_sets: HashSet<Vec<usize>> = HashSet::new();

    let register_backbone_path =
        |path: &[usize],
         b_min: &mut usize,
         sets: &mut Vec<BTreeSet<usize>>,
         seen: &mut HashSet<Vec<usize>>| {
            let bset = collect_unique_battles(path, start_node, graph);
            let cnt = bset.len();
            if cnt < *b_min {
                *b_min = cnt;
                sets.clear();
                seen.clear();
            }
            if cnt == *b_min {
                let key: Vec<usize> = bset.iter().copied().collect();
                if seen.insert(key) {
                    sets.push(bset);
                }
            }
        };

    for order in &init_orders {
        let stitched = stitch_node_path(start_node, order, &q_points, &q_dijks);
        register_backbone_path(
            &stitched,
            &mut b_min,
            &mut backbone_battle_sets,
            &mut seen_sets,
        );
    }

    // Stage 1b: Discover alternative B_min-battle backbones that unlock rich non-battle Safe Zones
    // (for example, choosing a different equal-battle corridor that opens up the Secret Room!).
    let safe_zones = find_valuable_safe_zones(graph, start_node);
    for zone_anchor in safe_zones.into_iter().take(8) {
        if let Some(alt_path) = find_min_battle_quest_path_via_anchor(
            graph,
            start_node,
            &reachable_quests,
            effective_required,
            zone_anchor,
            &q_points,
            &q_dijks,
            battle_first_cost,
        ) {
            register_backbone_path(
                &alt_path,
                &mut b_min,
                &mut backbone_battle_sets,
                &mut seen_sets,
            );
        }
    }

    // Stage 2: For each distinct B_min battle backbone, allow ONLY its mandatory battles (hard-blocking
    // every other battle tile in the dungeon!) and solve the joint Quest + Safe Scavenging route.
    let mut best_plan: Option<(AutoRoutePlan, i32)> = None;
    for allowed_battles in &backbone_battle_sets {
        if let Some((plan, rank)) = solve_joint_quest_and_profit_on_allowed_battles(
            snap,
            graph,
            start_node,
            &reachable_quests,
            effective_required,
            &quest_desc,
            allowed_battles,
            warnings.clone(),
            loc,
        ) {
            let is_better = match &best_plan {
                None => true,
                Some((best, best_rank)) => {
                    plan.battles < best.battles
                        || (plan.battles == best.battles
                            && (rank > *best_rank
                                || (rank == *best_rank && plan.total_steps < best.total_steps)))
                }
            };
            if is_better {
                best_plan = Some((plan, rank));
            }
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

/// Post-quest 0-battle safe curio sweep (when all quest objectives are already completed).
fn plan_post_quest_safe_profit(
    snap: &ExpeditionSnapshot,
    graph: &TileGraph,
    start_node: usize,
    quest_desc: &str,
    loc: &GameLocalization,
) -> AutoRoutePlan {
    let shovels = snap.supply_count("shovel");
    let food = snap.supply_count("food");

    let safe_edge_cost = |_u: usize, v: usize| -> Option<i64> {
        let node = &graph.nodes[v];
        if v != start_node && node.content.has_battle() {
            return None;
        }
        let mut cost = 4_i64;
        match node.content {
            TileContent::Trap => cost += 12,
            TileContent::HungerCheck => cost += if food >= 4 { 24 } else { 110 },
            TileContent::Obstacle => cost += if shovels > 0 { 35 } else { 200 },
            _ => {}
        }
        Some(cost)
    };

    let start_dijk = run_dijkstra(graph, start_node, safe_edge_cost);
    let empty_allowed = BTreeSet::new();
    let all_candidates =
        collect_profit_candidates(snap, graph, start_node, &start_dijk, &empty_allowed, true, loc);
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
    candidate_orders.extend(solve_exact_profit_dp(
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
            true,
            None,
            quest_desc,
            warnings.clone(),
            loc,
        );
        plan.completed = true;
        if rank > 0
            && best_plan.as_ref().is_none_or(|(best, best_rank)| {
                rank > *best_rank || (rank == *best_rank && plan.total_steps < best.total_steps)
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

fn collect_unique_battles(
    node_path: &[usize],
    start_node: usize,
    graph: &TileGraph,
) -> BTreeSet<usize> {
    let mut set = BTreeSet::new();
    for &nid in node_path.iter().skip(1) {
        if nid != start_node && graph.nodes[nid].content.has_battle() {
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

/// Find non-battle connected components ("Safe Zones") containing lootable curios/treasures,
/// returning each zone's richest anchor node sorted by total zone loot potential descending.
fn find_valuable_safe_zones(graph: &TileGraph, start_node: usize) -> Vec<usize> {
    let n = graph.nodes.len();
    let mut visited = vec![false; n];
    let mut zones: Vec<(i32, usize)> = Vec::new();

    for i in 0..n {
        if visited[i] || (i != start_node && graph.nodes[i].content.has_battle()) {
            continue;
        }
        let mut queue = VecDeque::new();
        queue.push_back(i);
        visited[i] = true;

        let mut total_pot = 0_i32;
        let mut best_anchor: Option<(i32, usize)> = None;

        while let Some(u) = queue.pop_front() {
            let node = &graph.nodes[u];
            if !node.content.has_battle() {
                let prof = curio_yield_profile(node, false);
                let val = prof.max_routing_weight();
                if val > 0 {
                    total_pot += val;
                    if best_anchor.is_none_or(|(bv, _)| val > bv) {
                        best_anchor = Some((val, u));
                    }
                }
            }
            for &v in &graph.adj[u] {
                if !visited[v] && (v == start_node || !graph.nodes[v].content.has_battle()) {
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

/// Find a minimum-battle path from `start_node` that visits `anchor_node` AND completes
/// `effective_required` targets from `quest_targets` (ending at a quest target).
#[allow(clippy::too_many_arguments)]
fn find_min_battle_quest_path_via_anchor<F>(
    graph: &TileGraph,
    start_node: usize,
    quest_targets: &[TargetSpec],
    effective_required: usize,
    anchor_node: usize,
    q_points: &[usize],
    q_dijks: &[DijkstraResult],
    battle_first_cost: F,
) -> Option<Vec<usize>>
where
    F: Fn(usize, usize) -> Option<i64> + Copy,
{
    let q = quest_targets.len();
    let dijk_anchor = run_dijkstra(graph, anchor_node, battle_first_cost);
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
        // Large-map heuristic: insert anchor into quest-only sequence at minimum battle-cost position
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
    allowed_battles: &BTreeSet<usize>,
    include_quest_pickup: bool,
    loc: &GameLocalization,
) -> Vec<TargetSpec> {
    let mut raw_candidates: Vec<(i64, SupplyDpItem)> = Vec::new();
    for (idx, n) in graph.nodes.iter().enumerate() {
        if start_dijk.dist[idx] == i64::MAX {
            continue;
        }
        if idx != start_node && n.content.has_battle() && !allowed_battles.contains(&idx) {
            continue;
        }
        let profile = curio_yield_profile(n, include_quest_pickup);
        if profile.has_any_action() {
            raw_candidates.push((
                start_dijk.dist[idx],
                SupplyDpItem {
                    node: idx,
                    prof: profile,
                    gated_flag: false,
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

    let assigned = solve_supply_allocation_dp(graph, &dp_items, &available_supplies);
    let allow_spatial_alternatives = dp_items.len() <= 14;

    let mut candidates = Vec::new();
    for (item, dp_sup) in dp_items.iter().zip(assigned.into_iter()) {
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

        let kind = if node.content == TileContent::SecretTreasure || node.is_secret {
            WaypointKind::SecretTreasure
        } else if node.curio.as_ref().is_some_and(|c| c.is_quest) || node.content.is_quest_content()
        {
            WaypointKind::Quest
        } else if p.is_treasure {
            WaypointKind::Treasure
        } else {
            WaypointKind::Curio
        };

        let title = node
            .curio
            .as_ref()
            .map(|c| c.name.clone())
            .unwrap_or_else(|| node.content.label_zh().into());

        let detail = if let Some(sup) = chosen_supply {
            format!("用{}", loc.supply_name(sup))
        } else if node.curio.as_ref().is_some_and(|c| c.is_quest) {
            "任务拾取".into()
        } else {
            "徒手".into()
        };

        candidates.push(TargetSpec {
            node: item.node,
            kind,
            title,
            detail,
            expected_loot: chosen_out.loot,
            routing_weight: chosen_out.routing_weight(),
            recommended_supply: chosen_supply.map(str::to_string),
            recommended_supply_name: chosen_supply.map(|s| loc.supply_name(s)),
        });
    }

    candidates
}

/// On the restricted graph allowing ONLY `allowed_battles` (zero extra battles!), jointly solve
/// completing `effective_required` quest targets AND collecting the best subset of safe curios.
#[allow(clippy::too_many_arguments)]
fn solve_joint_quest_and_profit_on_allowed_battles(
    snap: &ExpeditionSnapshot,
    graph: &TileGraph,
    start_node: usize,
    quest_targets: &[TargetSpec],
    effective_required: usize,
    quest_desc: &str,
    allowed_battles: &BTreeSet<usize>,
    warnings: Vec<String>,
    loc: &GameLocalization,
) -> Option<(AutoRoutePlan, i32)> {
    let shovels = snap.supply_count("shovel");
    let food = snap.supply_count("food");

    // STRICT ZERO-EXTRA-BATTLE CONSTRAINT: every battle outside `allowed_battles` is hard-blocked!
    let allowed_edge_cost = |_u: usize, v: usize| -> Option<i64> {
        let node = &graph.nodes[v];
        if v != start_node && node.content.has_battle() && !allowed_battles.contains(&v) {
            return None;
        }
        let mut cost = 4_i64;
        match node.content {
            TileContent::Trap => cost += 12,
            TileContent::HungerCheck => cost += if food >= 4 { 24 } else { 110 },
            TileContent::Obstacle => cost += if shovels > 0 { 35 } else { 200 },
            _ => {}
        }
        Some(cost)
    };

    let start_dijk = run_dijkstra(graph, start_node, allowed_edge_cost);

    let mut quest_items: Vec<TargetSpec> = quest_targets
        .iter()
        .filter(|t| start_dijk.dist[t.node] < i64::MAX)
        .cloned()
        .collect();
    if quest_items.len() < effective_required {
        return None;
    }

    let profit_candidates = collect_profit_candidates(
        snap,
        graph,
        start_node,
        &start_dijk,
        allowed_battles,
        false,
        loc,
    );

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
            false,
            None,
            quest_desc,
            warnings.clone(),
            loc,
        );
        // Verify all required quest targets are covered & zero extra battles
        let is_better = match &best_plan {
            None => true,
            Some((best, best_rank)) => {
                plan.battles < best.battles
                    || (plan.battles == best.battles
                        && (rank > *best_rank
                            || (rank == *best_rank && plan.total_steps < best.total_steps)))
            }
        };
        if is_better {
            best_plan = Some((plan, rank));
        }
    }

    best_plan
}

/// Visit at least `effective_required` of the first `q` targets and finish at
/// one of the first `last_limit` stops. Other pickups are optional.
#[allow(clippy::too_many_arguments)]
fn solve_exact_joint_quest_profit_dp(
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

    let mut mask_value = vec![0_i64; num_masks];
    for mask in 1..num_masks {
        let lsb = mask.trailing_zeros() as usize;
        mask_value[mask] = mask_value[mask ^ (1 << lsb)]
            + all_targets[subset_indices[lsb]].routing_weight as i64;
    }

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
    ranked.truncate(24);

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

/// Large-map solver: build optimal quest sequence, then greedily insert worthwhile zero-extra-battle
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

/// Exact bitmask DP over `subset_indices` (len <= 14) finding top `(mask, last)` states.
fn solve_exact_profit_dp(
    subset_indices: &[usize],
    all_candidates: &[TargetSpec],
    pair_dist: &[Vec<i64>],
    dijks: &[DijkstraResult],
    point_nodes: &[usize],
) -> Vec<Vec<usize>> {
    let k = subset_indices.len();
    if k == 0 {
        return Vec::new();
    }

    let mut node_to_bit: HashMap<usize, u32> = HashMap::new();
    for (local_i, &orig_i) in subset_indices.iter().enumerate() {
        node_to_bit.insert(all_candidates[orig_i].node, 1_u32 << local_i);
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

    let mut mask_value = vec![0_i64; num_masks];
    for mask in 1..num_masks {
        let lsb = mask.trailing_zeros() as usize;
        mask_value[mask] = mask_value[mask ^ (1 << lsb)]
            + all_candidates[subset_indices[lsb]].routing_weight as i64;
    }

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

    let mut ranked: Vec<(i64, usize, usize)> = Vec::new();
    for (mask, row) in dp.iter().enumerate().skip(1) {
        let val = mask_value[mask];
        for (last, &cost) in row.iter().enumerate() {
            if cost < inf {
                let net = val - cost;
                if net > -120 {
                    ranked.push((net, mask, last));
                }
            }
        }
    }
    ranked.sort_by_key(|a| std::cmp::Reverse(a.0));
    ranked.truncate(32);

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

fn compute_min_mandatory_battles(
    snap: &ExpeditionSnapshot,
    graph: &TileGraph,
    start_node: usize,
    quest_targets: &[TargetSpec],
    required_count: usize,
) -> (usize, Vec<TargetSpec>, usize, Vec<String>) {
    if required_count == 0 {
        return (0, Vec::new(), 0, Vec::new());
    }

    let shovels = snap.supply_count("shovel");
    let food = snap.supply_count("food");
    let battle_first_cost = |_u: usize, v: usize| -> Option<i64> {
        let node = &graph.nodes[v];
        let mut cost = 4_i64;
        if v != start_node && node.content.has_battle() {
            cost += BATTLE_AVOID_WEIGHT;
        }
        match node.content {
            TileContent::Trap => cost += 12,
            TileContent::HungerCheck => cost += if food >= 4 { 24 } else { 110 },
            TileContent::Obstacle => cost += if shovels > 0 { 35 } else { 200 },
            _ => {}
        }
        Some(cost)
    };

    let start_bf_dijk = run_dijkstra(graph, start_node, battle_first_cost);
    let mut warnings = Vec::new();
    let total_before = quest_targets.len();
    let reachable: Vec<TargetSpec> = quest_targets
        .iter()
        .filter(|t| start_bf_dijk.dist[t.node] < i64::MAX)
        .cloned()
        .collect();
    if reachable.len() < total_before {
        warnings.push("部分任务目标在当前地图拓扑中无法连通，已仅规划可达目标。".into());
    }

    let effective_required = required_count.min(reachable.len());
    if effective_required == 0 {
        return (0, reachable, 0, warnings);
    }

    let q = reachable.len();
    let mut q_points = Vec::with_capacity(q + 1);
    q_points.push(start_node);
    for t in &reachable {
        q_points.push(t.node);
    }

    let mut q_dijks = Vec::with_capacity(q + 1);
    q_dijks.push(start_bf_dijk);
    for t in &reachable {
        q_dijks.push(run_dijkstra(graph, t.node, battle_first_cost));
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

    let mut b_min = usize::MAX;
    for order in &init_orders {
        let stitched = stitch_node_path(start_node, order, &q_points, &q_dijks);
        let cnt = collect_unique_battles(&stitched, start_node, graph).len();
        if cnt < b_min {
            b_min = cnt;
        }
    }
    if b_min == usize::MAX {
        b_min = 0;
    }

    (b_min, reachable, effective_required, warnings)
}

// ============================================================================
// Mode 3: Bounty Raid
// ============================================================================

// One room or two corridor pickups per encounter. Only count the outcome of the
// chosen interaction, since a different supply can give a buff instead of loot.
fn bounty_loot_units(node: &TileNode, supply: Option<&str>) -> usize {
    let curio = node.curio.as_ref();
    if node.content.is_quest_content() || curio.is_some_and(|c| c.is_quest) {
        return 0;
    }
    let id = curio.and_then(|c| c.id.as_deref()).map(canonical_curio_id);
    if matches!(id, Some("sconce" | "cc_wine_crate" | "holy_fountain")) {
        return 0;
    }
    let out = curio_yield_profile(node, false).outcome_for(supply);
    if out.loot.is_zero() {
        0
    } else if node.is_room || node.is_secret || node.content == TileContent::SecretTreasure {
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

/// Close one optional encounter at a time, starting with the most distant.
/// Only loot that becomes unreachable counts. In an undirected map the regions
/// cut off by individual encounters are nested or disjoint. Reserve a quota for
/// every deeper encounter in the same region before crediting its entrance.
fn prune_bounty_battles(
    graph: &TileGraph,
    start: usize,
    optional: &[usize],
    blocked: &mut [bool],
    loot: &[usize],
) -> Vec<bool> {
    let mut reached = bounty_reachable(graph, start, blocked);
    loop {
        let mut changed = false;
        for &battle in optional {
            if !reached[battle] {
                continue;
            }
            blocked[battle] = true;
            let without = bounty_reachable(graph, start, blocked);
            let lost = |&i: &usize| reached[i] && !without[i];
            let fights = optional.iter().copied().filter(lost).count();
            let units: usize = (0..loot.len()).filter(lost).map(|i| loot[i]).sum();
            if units < 2 * fights {
                reached = without;
                changed = true;
            } else {
                blocked[battle] = false;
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

    // Pin the quest objectives and minimum battle set to the same feasible route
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
        mandatory = collect_unique_battles(&path, start_node, graph);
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

    let is_optional = |i: usize| {
        i != start_node && graph.nodes[i].content.has_battle() && !mandatory.contains(&i)
    };
    let depth = run_dijkstra(graph, start_node, |_, v| Some(i64::from(is_optional(v))));
    let mut optional: Vec<_> = (0..graph.nodes.len())
        .filter(|&i| is_optional(i) && depth.dist[i] < i64::MAX)
        .collect();

    let mut loot = vec![0; graph.nodes.len()];
    let mut outcomes = vec![CurioOutcome::NONE; graph.nodes.len()];
    for (i, n) in graph.nodes.iter().enumerate() {
        if depth.dist[i] == i64::MAX {
            continue;
        }
        let p = curio_yield_profile(n, completed);
        let (out, supply) = p.best_interaction(|s| snap.supply_count(s));
        if out.is_actionable() {
            outcomes[i] = out;
            if depth.dist[i] > 0 {
                loot[i] = bounty_loot_units(n, supply);
            }
        }
    }

    // For alternative entrances at equal depth, try closing the one
    // without loot on the battle tile first.
    optional.sort_by_key(|&i| (std::cmp::Reverse(depth.dist[i]), loot[i]));
    let mut blocked = vec![false; graph.nodes.len()];
    loop {
        let reached = prune_bounty_battles(graph, start_node, &optional, &mut blocked, &loot);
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
            let alloc = allocate_path_interactions(
                snap,
                graph,
                PlanMode::BountyRaid,
                &path,
                &quest_map,
                completed,
                Some(&loot),
                loc,
            );
            // A single supply may have been promised to several interactions,
            // or reserved for an obstacle. Recheck only distinct, collected loot.
            let mut actual = vec![0; graph.nodes.len()];
            for (&nid, &(out, sup)) in &alloc.chosen_by_node {
                if loot[nid] > 0 && out.is_actionable() {
                    actual[nid] = bounty_loot_units(&graph.nodes[nid], sup);
                }
            }
            if actual
                .iter()
                .enumerate()
                .any(|(i, &units)| reached[i] && units < loot[i])
            {
                let mut checked = blocked.clone();
                let available =
                    prune_bounty_battles(graph, start_node, &optional, &mut checked, &actual);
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
            let (mut plan, rank) = build_auto_plan_from_path(
                snap,
                graph,
                PlanMode::BountyRaid,
                &path,
                &quest_map,
                completed,
                Some(&loot),
                &quest_desc,
                warnings.clone(),
                loc,
            );
            plan.completed = completed;
            plan.extra_battles = plan.battles.saturating_sub(mandatory.len());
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
    let dijks: Vec<_> = points
        .iter()
        .map(|&from| {
            run_dijkstra(graph, from, |_, v| {
                if blocked[v] {
                    return None;
                }
                Some(
                    4 + match graph.nodes[v].content {
                        TileContent::Trap => 12,
                        TileContent::HungerCheck => {
                            if food >= 4 {
                                24
                            } else {
                                110
                            }
                        }
                        TileContent::Obstacle => {
                            if shovels > 0 {
                                35
                            } else {
                                200
                            }
                        }
                        _ => 0,
                    },
                )
            })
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
    include_quest_pickup: bool,
    gated_loot: Option<&[usize]>,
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

    // 2. Run exact DP supply allocation across all interactive items on `node_path`
    let path_alloc = allocate_path_interactions(
        snap,
        graph,
        mode,
        node_path,
        quest_map,
        include_quest_pickup,
        gated_loot,
        loc,
    );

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
                recommended_supply: spec.recommended_supply.clone(),
                recommended_supply_name: spec.recommended_supply_name.clone(),
                has_battle: nid != node_path[0] && graph.nodes[nid].content.has_battle(),
                will_backtrack_after: will_backtrack,
                return_room_id: return_room,
            });
        }
    }

    // 3. Exact deduplicated hazard, step, and supply accounting
    let total_steps = steps.len().saturating_sub(1);
    let corridor_steps = steps.iter().skip(1).filter(|s| !s.is_room).count();
    let backtrack_steps = steps.iter().skip(1).filter(|s| s.is_backtrack).count();
    let turnaround_count = steps.iter().filter(|s| s.is_turnaround).count();
    let rooms_entered = steps.iter().skip(1).filter(|s| s.is_room).count();

    let mut seen_hazard_nodes = HashSet::from([node_path[0]]);
    let mut battles = 0usize;
    let mut obstacles = 0usize;
    let mut traps = 0usize;
    let mut hunger_checks = 0usize;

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
            TileContent::Trap => traps += 1,
            TileContent::HungerCheck => hunger_checks += 1,
            _ => {}
        }
    }

    let expected_units = path_alloc.expected_units;
    let curios_collected = path_alloc.curios_collected;
    let supplies_needed = path_alloc.supplies_needed;

    // Internal travel-vs-detour efficiency rank (strictly internal for candidate ordering)
    let shovels_stock = snap.supply_count("shovel") as usize;
    let food_stock = snap.supply_count("food") as usize;
    let forward_steps = total_steps.saturating_sub(backtrack_steps);
    let step_penalty = (forward_steps as i32) * 4 + (backtrack_steps as i32) * 5;
    let obstacle_penalty = (obstacles.min(shovels_stock) as i32) * 35
        + (obstacles.saturating_sub(shovels_stock) as i32) * 200;
    let trap_penalty = (traps as i32) * 12;
    let covered_hunger = (food_stock / 4).min(hunger_checks);
    let uncovered_hunger = hunger_checks.saturating_sub(covered_hunger);
    let hunger_penalty = (covered_hunger as i32) * 24 + (uncovered_hunger as i32) * 110;
    let route_rank = path_alloc.total_routing_weight
        - step_penalty
        - obstacle_penalty
        - trap_penalty
        - hunger_penalty;

    if path_alloc.skipped_on_path > 0 {
        warnings.push(format!(
            "沿途跳过 {} 处缺道具高风险奇物",
            path_alloc.skipped_on_path
        ));
    }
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
            hunger_checks,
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
        hunger_checks: 0,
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
