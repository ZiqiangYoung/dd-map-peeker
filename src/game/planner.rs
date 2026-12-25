use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet, BinaryHeap, HashMap, HashSet, VecDeque};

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
    /// Risk-vs-reward route: refuses meaningless low-payout fights, breaks through optional battles for heavy bounties.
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
            Self::BountyRaid => "拒打亏本恶仗，仅在重宝回报远超战损时破敌",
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
    pub value_score: i32,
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
    pub estimated_profit: i32,
    pub net_score: i32,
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
    value_score: i32,
    recommended_supply: Option<String>,
    recommended_supply_name: Option<String>,
}

fn plan_fastest_quest(
    snap: &ExpeditionSnapshot,
    graph: &TileGraph,
    start_node: usize,
    loc: &GameLocalization,
) -> AutoRoutePlan {
    let (mut candidates, required_count, quest_desc) = identify_quest_targets(snap, graph);

    if required_count == 0 {
        return empty_plan(
            PlanMode::FastestQuest,
            graph,
            start_node,
            true,
            true,
            format!("{quest_desc}：任务目标已全部达成，可立即返回城镇！"),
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
    let mut best_plan: Option<(i64, AutoRoutePlan)> = None;
    for order in candidate_orders {
        let stitched = stitch_node_path(start_node, &order, &point_nodes, &dijks);
        let plan = build_auto_plan_from_path(
            snap,
            graph,
            PlanMode::FastestQuest,
            &stitched,
            &candidates,
            &order,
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
) -> (Vec<TargetSpec>, usize, String) {
    let mut targets = Vec::new();

    match snap.quest_type.as_str() {
        "kill_boss" => {
            for (idx, n) in graph.nodes.iter().enumerate() {
                if n.content.is_boss() {
                    let detail = n
                        .encounter_summary
                        .as_deref()
                        .map(|s| format!("敌方阵容: {s}"))
                        .unwrap_or_else(|| "抵达 Boss 房并击败区域 Boss 即可完成任务".into());
                    targets.push(TargetSpec {
                        node: idx,
                        kind: WaypointKind::Boss,
                        title: format!("击杀 Boss · {}", area_short_label(snap, &n.area_id)),
                        detail,
                        value_score: 0,
                        recommended_supply: None,
                        recommended_supply_name: None,
                    });
                }
            }
            let req = targets.len();
            (targets, req, "击杀区域 Boss".into())
        }
        "cleanse" => {
            for (idx, n) in graph.nodes.iter().enumerate() {
                if n.is_room && !n.is_secret && n.content.has_battle() {
                    let detail = n
                        .encounter_summary
                        .as_deref()
                        .map(|s| format!("{} · {}", n.content.label_zh(), s))
                        .unwrap_or_else(|| n.content.label_zh().into());
                    targets.push(TargetSpec {
                        node: idx,
                        kind: WaypointKind::CleanseBattle,
                        title: format!("清理房间战斗 · {}", area_short_label(snap, &n.area_id)),
                        detail,
                        value_score: 0,
                        recommended_supply: None,
                        recommended_supply_name: None,
                    });
                }
            }
            let req = targets.len();
            (targets, req, format!("清理剩余 {} 处房间战斗", req))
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
                        .unwrap_or_else(|| "★任务目标".into());
                    let detail = n
                        .curio
                        .as_ref()
                        .map(|c| c.tip.clone())
                        .unwrap_or_else(|| n.content.label_zh().into());
                    targets.push(TargetSpec {
                        node: idx,
                        kind: WaypointKind::Quest,
                        title,
                        detail,
                        value_score: 0,
                        recommended_supply: None,
                        recommended_supply_name: None,
                    });
                }
            }
            let req = targets.len();
            let desc = if snap.quest_type == "activate" {
                format!("激活剩余 {} 处任务奇物", req)
            } else {
                format!("收集剩余 {} 处任务物品", req)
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
                            value_score: 0,
                            recommended_supply: None,
                            recommended_supply_name: None,
                        });
                    }
                }
            }
            // Darkest Dungeon 90% exploration threshold: ceil(0.9 * total_rooms)
            let required_total = (total_rooms * 9).div_ceil(10);
            let needed = required_total.saturating_sub(visited_rooms);
            let desc = format!(
                "探索 90% 房间 (已探 {visited_rooms}/{total_rooms}，还需 {needed} 间)"
            );
            (targets, needed, desc)
        }
        _ => {
            // Generic / plot_quest fallback: prefer Boss -> Quest targets -> Room battles -> 90% rooms
            for (idx, n) in graph.nodes.iter().enumerate() {
                if n.content.is_boss() {
                    let detail = n
                        .encounter_summary
                        .as_deref()
                        .map(|s| format!("剧情 Boss · {s}"))
                        .unwrap_or_else(|| "剧情 Boss 目标".into());
                    targets.push(TargetSpec {
                        node: idx,
                        kind: WaypointKind::Boss,
                        title: format!("Boss · {}", area_short_label(snap, &n.area_id)),
                        detail,
                        value_score: 0,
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
                    targets.push(TargetSpec {
                        node: idx,
                        kind: WaypointKind::Quest,
                        title: n
                            .curio
                            .as_ref()
                            .map(|c| c.name.clone())
                            .unwrap_or_else(|| "★任务目标".into()),
                        detail: n.content.label_zh().into(),
                        value_score: 0,
                        recommended_supply: None,
                        recommended_supply_name: None,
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
                            value_score: 0,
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
// Mode 2: Combat-Avoidance Maximum Profit Route
// ============================================================================

#[derive(Debug, Clone, Copy)]
struct CurioProfitProfile {
    bare_value: i32,
    rec_supply: Option<&'static str>,
    rec_value: i32,
    alt_supply: Option<&'static str>,
    alt_value: i32,
    is_treasure: bool,
}

fn curio_profit_profile(node: &TileNode, include_quest_value: bool) -> CurioProfitProfile {
    if node.content == TileContent::SecretTreasure {
        return CurioProfitProfile {
            bare_value: 260,
            rec_supply: Some("skeleton_key"),
            rec_value: 1000,
            alt_supply: None,
            alt_value: 0,
            is_treasure: true,
        };
    }

    let Some(curio) = &node.curio else {
        if include_quest_value && node.content.is_quest_content() {
            return CurioProfitProfile {
                bare_value: 350,
                rec_supply: None,
                rec_value: 0,
                alt_supply: None,
                alt_value: 0,
                is_treasure: false,
            };
        }
        return CurioProfitProfile {
            bare_value: 0,
            rec_supply: None,
            rec_value: 0,
            alt_supply: None,
            alt_value: 0,
            is_treasure: false,
        };
    };

    if curio.is_quest {
        return CurioProfitProfile {
            bare_value: if include_quest_value { 350 } else { 0 },
            rec_supply: None,
            rec_value: 0,
            alt_supply: None,
            alt_value: 0,
            is_treasure: false,
        };
    }

    match curio.id.as_deref().map(canonical_curio_id) {
        Some("secret_stash") => CurioProfitProfile {
            bare_value: 260,
            rec_supply: Some("skeleton_key"),
            rec_value: 1000,
            alt_supply: None,
            alt_value: 0,
            is_treasure: true,
        },
        // Tier A: Treasure chests & cabinets
        Some("heirloom_chest") => CurioProfitProfile {
            bare_value: 110,
            rec_supply: Some("skeleton_key"),
            rec_value: 280,
            alt_supply: Some("antivenom"),
            alt_value: 180,
            is_treasure: true,
        },
        Some("locked_display_cabinet") | Some("cc_treasure_chest") => CurioProfitProfile {
            bare_value: 100,
            rec_supply: Some("skeleton_key"),
            rec_value: 260,
            alt_supply: Some("shovel"),
            alt_value: 175,
            is_treasure: true,
        },
        Some("locked_strongbox") => CurioProfitProfile {
            bare_value: 95,
            rec_supply: Some("skeleton_key"),
            rec_value: 250,
            alt_supply: Some("shovel"),
            alt_value: 170,
            is_treasure: true,
        },
        Some("locked_sarcophagus") => CurioProfitProfile {
            bare_value: 90,
            rec_supply: Some("skeleton_key"),
            rec_value: 240,
            alt_supply: Some("shovel"),
            alt_value: 165,
            is_treasure: true,
        },
        Some("lost_luggage") => CurioProfitProfile {
            bare_value: 105,
            rec_supply: Some("skeleton_key"),
            rec_value: 260,
            alt_supply: Some("antivenom"),
            alt_value: 175,
            is_treasure: true,
        },
        Some("barnacle_crusted_chest") => CurioProfitProfile {
            bare_value: 0,
            rec_supply: Some("shovel"),
            rec_value: 240,
            alt_supply: None,
            alt_value: 0,
            is_treasure: true,
        },
        Some("giant_oyster") => CurioProfitProfile {
            bare_value: 0,
            rec_supply: Some("shovel"),
            rec_value: 260,
            alt_supply: Some("dog_treats"),
            alt_value: 120,
            is_treasure: true,
        },
        Some("shallow_grave") => CurioProfitProfile {
            bare_value: 0,
            rec_supply: Some("shovel"),
            rec_value: 230,
            alt_supply: None,
            alt_value: 0,
            is_treasure: true,
        },
        Some("giant_fish_carcass") => CurioProfitProfile {
            bare_value: 0,
            rec_supply: Some("medicinal_herbs"),
            rec_value: 240,
            alt_supply: None,
            alt_value: 0,
            is_treasure: true,
        },
        // Tier B: Safe & supply-cleansed loot curios
        Some("unlocked_strongbox") => CurioProfitProfile {
            bare_value: 165,
            rec_supply: None,
            rec_value: 0,
            alt_supply: None,
            alt_value: 0,
            is_treasure: true,
        },
        Some("ancestors_knapsack") => CurioProfitProfile {
            bare_value: 155,
            rec_supply: None,
            rec_value: 0,
            alt_supply: None,
            alt_value: 0,
            is_treasure: false,
        },
        Some("discarded_pack") => CurioProfitProfile {
            bare_value: 145,
            rec_supply: None,
            rec_value: 0,
            alt_supply: None,
            alt_value: 0,
            is_treasure: false,
        },
        Some("ancient_coffin") => CurioProfitProfile {
            bare_value: 140,
            rec_supply: None,
            rec_value: 0,
            alt_supply: None,
            alt_value: 0,
            is_treasure: false,
        },
        Some("decorative_urn") => CurioProfitProfile {
            bare_value: 0,
            rec_supply: Some("holy_water"),
            rec_value: 190,
            alt_supply: None,
            alt_value: 0,
            is_treasure: false,
        },
        Some("old_tree") => CurioProfitProfile {
            bare_value: 0,
            rec_supply: Some("antivenom"),
            rec_value: 185,
            alt_supply: None,
            alt_value: 0,
            is_treasure: false,
        },
        Some("cc_hive") | Some("cc_egg_cluster") => CurioProfitProfile {
            bare_value: 0,
            rec_supply: Some("torch"),
            rec_value: 180,
            alt_supply: None,
            alt_value: 0,
            is_treasure: false,
        },
        Some("iron_maiden") => CurioProfitProfile {
            bare_value: 0,
            rec_supply: Some("medicinal_herbs"),
            rec_value: 175,
            alt_supply: None,
            alt_value: 0,
            is_treasure: false,
        },
        Some("mummified_remains") | Some("knife_rack") | Some("cc_bone_pile") => {
            CurioProfitProfile {
                bare_value: 0,
                rec_supply: Some("bandage"),
                rec_value: 175,
                alt_supply: None,
                alt_value: 0,
                is_treasure: false,
            }
        }
        Some("cosmic_spiderweb") => CurioProfitProfile {
            bare_value: 0,
            rec_supply: Some("bandage"),
            rec_value: 165,
            alt_supply: None,
            alt_value: 0,
            is_treasure: false,
        },
        Some("pile_of_bones") => CurioProfitProfile {
            bare_value: 0,
            rec_supply: Some("holy_water"),
            rec_value: 175,
            alt_supply: None,
            alt_value: 0,
            is_treasure: false,
        },
        Some("cc_wine_crate") => CurioProfitProfile {
            bare_value: 0,
            rec_supply: Some("shovel"),
            rec_value: 175,
            alt_supply: Some("antivenom"),
            alt_value: 75,
            is_treasure: false,
        },
        Some("alchemy_table") => CurioProfitProfile {
            bare_value: 0,
            rec_supply: Some("medicinal_herbs"),
            rec_value: 170,
            alt_supply: Some("torch"),
            alt_value: 60,
            is_treasure: false,
        },
        Some("cc_bloodflower") => CurioProfitProfile {
            bare_value: 0,
            rec_supply: Some("shovel"),
            rec_value: 170,
            alt_supply: Some("holy_water"),
            alt_value: 75,
            is_treasure: false,
        },
        Some("dinner_cart") | Some("cc_food_cart") => CurioProfitProfile {
            bare_value: 0,
            rec_supply: Some("medicinal_herbs"),
            rec_value: 165,
            alt_supply: None,
            alt_value: 0,
            is_treasure: false,
        },
        Some("makeshift_dining_table") => CurioProfitProfile {
            bare_value: 0,
            rec_supply: Some("medicinal_herbs"),
            rec_value: 160,
            alt_supply: None,
            alt_value: 0,
            is_treasure: false,
        },
        Some("beast_carcass") => CurioProfitProfile {
            bare_value: 0,
            rec_supply: Some("medicinal_herbs"),
            rec_value: 145,
            alt_supply: None,
            alt_value: 0,
            is_treasure: false,
        },
        Some("crate") | Some("sack") => CurioProfitProfile {
            bare_value: 95,
            rec_supply: None,
            rec_value: 0,
            alt_supply: None,
            alt_value: 0,
            is_treasure: false,
        },
        Some("sconce") => CurioProfitProfile {
            bare_value: 45,
            rec_supply: None,
            rec_value: 0,
            alt_supply: None,
            alt_value: 0,
            is_treasure: false,
        },
        // Tier C: Beneficial stress-heal / buff / quirk-removal curios
        Some("eerie_coral") => CurioProfitProfile {
            bare_value: 0,
            rec_supply: Some("medicinal_herbs"),
            rec_value: 135,
            alt_supply: None,
            alt_value: 0,
            is_treasure: false,
        },
        Some("eldritch_altar") | Some("troubling_effigy") => CurioProfitProfile {
            bare_value: 0,
            rec_supply: Some("holy_water"),
            rec_value: 130,
            alt_supply: None,
            alt_value: 0,
            is_treasure: false,
        },
        Some("pile_of_scrolls") => CurioProfitProfile {
            bare_value: 0,
            rec_supply: Some("torch"),
            rec_value: 130,
            alt_supply: None,
            alt_value: 0,
            is_treasure: false,
        },
        Some("holy_fountain") => CurioProfitProfile {
            bare_value: 80,
            rec_supply: Some("holy_water"),
            rec_value: 120,
            alt_supply: None,
            alt_value: 0,
            is_treasure: false,
        },
        Some("skull_altar") => CurioProfitProfile {
            bare_value: 115,
            rec_supply: None,
            rec_value: 0,
            alt_supply: None,
            alt_value: 0,
            is_treasure: false,
        },
        Some("pristine_fountain") => CurioProfitProfile {
            bare_value: 70,
            rec_supply: Some("holy_water"),
            rec_value: 105,
            alt_supply: None,
            alt_value: 0,
            is_treasure: false,
        },
        Some("confession_booth") | Some("cc_damned_fountain") => CurioProfitProfile {
            bare_value: 0,
            rec_supply: Some("holy_water"),
            rec_value: 100,
            alt_supply: None,
            alt_value: 0,
            is_treasure: false,
        },
        Some("altar_of_light") => CurioProfitProfile {
            bare_value: 65,
            rec_supply: Some("holy_water"),
            rec_value: 95,
            alt_supply: None,
            alt_value: 0,
            is_treasure: false,
        },
        Some("ships_figurehead") => CurioProfitProfile {
            bare_value: 85,
            rec_supply: None,
            rec_value: 0,
            alt_supply: None,
            alt_value: 0,
            is_treasure: false,
        },
        Some("fish_idol") => CurioProfitProfile {
            bare_value: 0,
            rec_supply: Some("holy_water"),
            rec_value: 85,
            alt_supply: None,
            alt_value: 0,
            is_treasure: false,
        },
        Some("moonshine_barrel") => CurioProfitProfile {
            bare_value: 0,
            rec_supply: Some("medicinal_herbs"),
            rec_value: 85,
            alt_supply: None,
            alt_value: 0,
            is_treasure: false,
        },
        Some("suit_of_armor") => CurioProfitProfile {
            bare_value: 70,
            rec_supply: None,
            rec_value: 0,
            alt_supply: None,
            alt_value: 0,
            is_treasure: false,
        },
        // Explicit danger / negative-EV gamble curios: never worth detouring
        Some("shamblers_altar")
        | Some("sacrificial_stone")
        | Some("stack_of_books")
        | Some("bookshelf")
        | Some("occult_scrawlings")
        | Some("sarcophagus")
        | Some("travellers_tent")
        | Some("bas_relief") => CurioProfitProfile {
            bare_value: 0,
            rec_supply: None,
            rec_value: 0,
            alt_supply: None,
            alt_value: 0,
            is_treasure: false,
        },
        // Unknown curio fallback: conservative
        _ => {
            if curio.risk == CurioRisk::Safe {
                CurioProfitProfile {
                    bare_value: 80,
                    rec_supply: None,
                    rec_value: 0,
                    alt_supply: None,
                    alt_value: 0,
                    is_treasure: false,
                }
            } else {
                CurioProfitProfile {
                    bare_value: 0,
                    rec_supply: None,
                    rec_value: 0,
                    alt_supply: None,
                    alt_value: 0,
                    is_treasure: false,
                }
            }
        }
    }
}

const BATTLE_AVOID_WEIGHT: i64 = 1_000_000;

fn plan_safe_max_profit(
    snap: &ExpeditionSnapshot,
    graph: &TileGraph,
    start_node: usize,
    loc: &GameLocalization,
) -> AutoRoutePlan {
    let (quest_targets, required_count, quest_desc) = identify_quest_targets(snap, graph);

    // If the quest is already completed, plan a strictly 0-battle max-profit sweep before returning.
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
    // every other battle tile in the dungeon!) and solve the joint Quest + Max-Profit route.
    let mut best_plan: Option<AutoRoutePlan> = None;
    for allowed_battles in &backbone_battle_sets {
        if let Some(plan) = solve_joint_quest_and_profit_on_allowed_battles(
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
                Some(best) => {
                    plan.battles < best.battles
                        || (plan.battles == best.battles
                            && (plan.net_score > best.net_score
                                || (plan.net_score == best.net_score
                                    && plan.total_steps < best.total_steps)))
                }
            };
            if is_better {
                best_plan = Some(plan);
            }
        }
    }

    best_plan.unwrap_or_else(|| {
        empty_plan(
            PlanMode::SafeMaxProfit,
            graph,
            start_node,
            false,
            false,
            "未能生成避战任务收益路线。".into(),
            warnings,
        )
    })
}

/// Post-quest 0-battle maximum profit sweep (when all quest objectives are already completed).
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
    let (all_candidates, skipped_no_supply) =
        collect_profit_candidates(snap, graph, &start_dijk, &empty_allowed, true, loc);

    let mut warnings = Vec::new();
    if skipped_no_supply > 0 {
        warnings.push(format!(
            "已自动跳过 {} 处缺少对应安全补给的高风险奇物（避免徒手染病/流血/加压）。",
            skipped_no_supply
        ));
    }

    if all_candidates.is_empty() {
        return empty_plan(
            PlanMode::SafeMaxProfit,
            graph,
            start_node,
            true,
            true,
            format!("{quest_desc}：任务目标已全部达成，周边无额外零战斗收益点，可直接返回城镇！"),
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
            let net_a = all_candidates[a].value_score as i64 - pair_dist[0][a + 1];
            let net_b = all_candidates[b].value_score as i64 - pair_dist[0][b + 1];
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

    let mut best_plan: Option<AutoRoutePlan> = None;
    for order in candidate_orders {
        if order.is_empty() {
            continue;
        }
        let stitched = stitch_node_path(start_node, &order, &point_nodes, &dijks);
        let mut plan = build_auto_plan_from_path(
            snap,
            graph,
            PlanMode::SafeMaxProfit,
            &stitched,
            &all_candidates,
            &order,
            quest_desc,
            warnings.clone(),
            loc,
        );
        plan.completed = true;
        if plan.net_score > 0
            && best_plan.as_ref().is_none_or(|best| {
                plan.net_score > best.net_score
                    || (plan.net_score == best.net_score && plan.total_steps < best.total_steps)
            })
        {
            best_plan = Some(plan);
        }
    }

    best_plan.unwrap_or_else(|| {
        empty_plan(
            PlanMode::SafeMaxProfit,
            graph,
            start_node,
            true,
            true,
            format!("{quest_desc}：任务目标已达成，周边安全点位代价高于收益，可直接返回城镇！"),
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

/// Find non-battle connected components ("Safe Zones") containing valuable curios/treasures,
/// returning each zone's highest-value anchor node sorted by total zone loot potential descending.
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
                let prof = curio_profit_profile(node, false);
                let val = prof.bare_value.max(prof.rec_value).max(prof.alt_value);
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

/// Collect reachable lootable profit candidates with greedy supply allocation (scarce items first).
fn collect_profit_candidates(
    snap: &ExpeditionSnapshot,
    graph: &TileGraph,
    start_dijk: &DijkstraResult,
    allowed_battles: &BTreeSet<usize>,
    include_quest_value: bool,
    loc: &GameLocalization,
) -> (Vec<TargetSpec>, usize) {
    struct RawProfitCandidate {
        node: usize,
        profile: CurioProfitProfile,
        start_dist: i64,
    }

    let mut raw_candidates = Vec::new();
    for (idx, n) in graph.nodes.iter().enumerate() {
        if start_dijk.dist[idx] == i64::MAX {
            continue;
        }
        if n.content.has_battle() && !allowed_battles.contains(&idx) {
            continue;
        }
        let profile = curio_profit_profile(n, include_quest_value);
        if profile.bare_value > 0 || profile.rec_value > 0 || profile.alt_value > 0 {
            raw_candidates.push(RawProfitCandidate {
                node: idx,
                profile,
                start_dist: start_dijk.dist[idx],
            });
        }
    }

    raw_candidates.sort_by(|a, b| {
        let gain_a = a.profile.rec_value.max(a.profile.alt_value) - a.profile.bare_value;
        let gain_b = b.profile.rec_value.max(b.profile.alt_value) - b.profile.bare_value;
        gain_b
            .cmp(&gain_a)
            .then_with(|| b.profile.rec_value.cmp(&a.profile.rec_value))
            .then_with(|| a.start_dist.cmp(&b.start_dist))
    });

    let mut remaining_supplies: HashMap<String, i32> = snap
        .supplies
        .iter()
        .map(|(k, v)| (k.clone(), v.amount))
        .collect();

    let mut candidates = Vec::new();
    let mut skipped_no_supply = 0usize;

    for rc in raw_candidates {
        let node = &graph.nodes[rc.node];
        let p = rc.profile;

        let mut chosen_val = p.bare_value;
        let mut chosen_supply: Option<&'static str> = None;

        if let Some(sup) = p.rec_supply
            && p.rec_value > chosen_val
            && remaining_supplies.get(sup).copied().unwrap_or(0) > 0
        {
            chosen_val = p.rec_value;
            chosen_supply = Some(sup);
        } else if let Some(sup) = p.alt_supply
            && p.alt_value > chosen_val
            && remaining_supplies.get(sup).copied().unwrap_or(0) > 0
        {
            chosen_val = p.alt_value;
            chosen_supply = Some(sup);
        }

        if chosen_val <= 0 {
            skipped_no_supply += 1;
            continue;
        }

        if let Some(sup) = chosen_supply
            && let Some(cnt) = remaining_supplies.get_mut(sup)
        {
            *cnt -= 1;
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
            format!("使用{} · 预估收益 +{}", loc.supply_name(sup), chosen_val)
        } else if node.curio.as_ref().is_some_and(|c| c.is_quest) {
            format!("零战斗顺路收集任务物品 · 收益 +{}", chosen_val)
        } else {
            format!("徒手安全交互 · 预估收益 +{}", chosen_val)
        };

        candidates.push(TargetSpec {
            node: rc.node,
            kind,
            title,
            detail,
            value_score: chosen_val,
            recommended_supply: chosen_supply.map(str::to_string),
            recommended_supply_name: chosen_supply.map(|s| loc.supply_name(s)),
        });
    }

    (candidates, skipped_no_supply)
}

/// On the restricted graph allowing ONLY `allowed_battles` (zero extra battles!), jointly solve
/// completing `effective_required` quest targets AND collecting the maximum-profit subset of safe loot.
#[allow(clippy::too_many_arguments)]
fn solve_joint_quest_and_profit_on_allowed_battles(
    snap: &ExpeditionSnapshot,
    graph: &TileGraph,
    start_node: usize,
    quest_targets: &[TargetSpec],
    effective_required: usize,
    quest_desc: &str,
    allowed_battles: &BTreeSet<usize>,
    mut warnings: Vec<String>,
    loc: &GameLocalization,
) -> Option<AutoRoutePlan> {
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

    let (profit_candidates, skipped_no_supply) =
        collect_profit_candidates(snap, graph, &start_dijk, allowed_battles, false, loc);
    if skipped_no_supply > 0 {
        warnings.push(format!(
            "已自动跳过 {} 处缺少对应安全补给的高风险奇物（避免徒手染病/流血/加压）。",
            skipped_no_supply
        ));
    }

    // Merge loot values onto quest targets that share the same tile (e.g. BattleAndTreasure in cleanse)
    let quest_node_idx: HashMap<usize, usize> = quest_items
        .iter()
        .enumerate()
        .map(|(i, t)| (t.node, i))
        .collect();
    let mut extra_profits: Vec<TargetSpec> = Vec::new();
    for p in profit_candidates {
        if let Some(&qi) = quest_node_idx.get(&p.node) {
            let qt = &mut quest_items[qi];
            qt.value_score += p.value_score;
            if qt.recommended_supply.is_none() {
                qt.recommended_supply = p.recommended_supply;
                qt.recommended_supply_name = p.recommended_supply_name;
            }
            if p.value_score > 0 {
                qt.detail = format!("{} · 顺路{}", qt.detail, p.detail);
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
            &all_idx,
            &all_targets,
            &pair_dist,
            &dijks,
            &point_nodes,
        ));
    } else {
        // Hybrid for large maps:
        // 1) If q <= 13, exact joint DP with all q quests + top (14 - q) highest-value profit spots
        if q <= 13 {
            let mut p_indices: Vec<usize> = (q..m_all).collect();
            p_indices.sort_by_key(|&idx| std::cmp::Reverse(all_targets[idx].value_score));
            p_indices.truncate(14 - q);
            let mut subset: Vec<usize> = (0..q).collect();
            subset.extend(p_indices);
            candidate_orders.extend(solve_exact_joint_quest_profit_dp(
                q,
                effective_required,
                &subset,
                &all_targets,
                &pair_dist,
                &dijks,
                &point_nodes,
            ));
        }

        // 2) Full-set quest backbone + greedy best-position insertion of ALL profitable spots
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

    let mut best_plan: Option<AutoRoutePlan> = None;
    for order in candidate_orders {
        if order.is_empty() {
            continue;
        }
        let stitched = stitch_node_path(start_node, &order, &point_nodes, &dijks);
        let plan = build_auto_plan_from_path(
            snap,
            graph,
            PlanMode::SafeMaxProfit,
            &stitched,
            &all_targets,
            &order,
            quest_desc,
            warnings.clone(),
            loc,
        );
        // Verify all required quest targets are covered & zero extra battles
        let is_better = match &best_plan {
            None => true,
            Some(best) => {
                plan.battles < best.battles
                    || (plan.battles == best.battles
                        && (plan.net_score > best.net_score
                            || (plan.net_score == best.net_score
                                && plan.total_steps < best.total_steps)))
            }
        };
        if is_better {
            best_plan = Some(plan);
        }
    }

    best_plan
}

/// Exact joint bitmask DP over `subset_indices` (first `q` entries are quest targets, rest are profit spots,
/// total len <= 14). Every returned order completes at least `effective_required` quest targets and ends at a quest target.
fn solve_exact_joint_quest_profit_dp(
    q: usize,
    effective_required: usize,
    subset_indices: &[usize],
    all_targets: &[TargetSpec],
    pair_dist: &[Vec<i64>],
    dijks: &[DijkstraResult],
    point_nodes: &[usize],
) -> Vec<Vec<usize>> {
    let k = subset_indices.len();
    if k == 0 || q == 0 || q > k {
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
        mask_value[mask] =
            mask_value[mask ^ (1 << lsb)] + all_targets[subset_indices[lsb]].value_score as i64;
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
        // Require ending at a quest target (`last < q`) so the route completes the quest at its final stop
        for (last, &cost) in row.iter().enumerate().take(q) {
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

/// Large-map solver: build optimal quest sequence, then greedily insert profitable zero-extra-battle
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

    let mut seq = if q <= 15 {
        solve_exact_subset_tsp(q, effective_required, &q_pair, &q_cover)
            .into_iter()
            .next()?
    } else {
        solve_heuristic_subset_tsp(q, effective_required, &q_pair, q_dijks, q_points)
    };
    if seq.is_empty() {
        return None;
    }

    let m_all = all_targets.len();
    let mut picked = vec![false; m_all];
    for &idx in &seq {
        picked[idx] = true;
    }

    // Mark any extra profit targets already passed through on the quest backbone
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

    // Iteratively insert the remaining extra profit target with maximum positive net gain
    loop {
        let mut best_ins: Option<(i64, usize, usize)> = None; // (gain, target_idx, insert_pos)
        for cand in q..m_all {
            if picked[cand] {
                continue;
            }
            let val = all_targets[cand].value_score as i64;
            for pos in 0..seq.len() {
                let prev_pt = if pos == 0 { 0 } else { seq[pos - 1] + 1 };
                let next_pt = seq[pos] + 1;
                let old_c = pair_dist[prev_pt][next_pt];
                let d1 = pair_dist[prev_pt][cand + 1];
                let d2 = pair_dist[cand + 1][next_pt];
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

    // 2-opt on prefix `0..seq.len() - 1` so final stop remains the quest completion target
    if seq.len() >= 4 {
        let last_idx = seq.len() - 1;
        two_opt_improve(&mut seq[..last_idx], pair_dist);
    }

    Some(seq)
}

/// Exact bitmask DP over `subset_indices` (len <= 14) finding top `(mask, last)` states by `value(mask) - dp[mask][last]`.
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
        mask_value[mask] =
            mask_value[mask ^ (1 << lsb)] + all_candidates[subset_indices[lsb]].value_score as i64;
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

    // Collect top candidate subsets by estimated net profit (plus best full/large subsets)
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
            let gain = all_candidates[j].value_score as i64 - d;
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
// Mode 3: Bounty Raid ("不打无意义的架，重赏之下必有勇夫")
// ============================================================================

/// Tactical combat attrition threshold per optional battle.
/// Empty battles (+0) and low/mid-payout curios (< 225 + travel cost) are strictly skipped,
/// while heavy bounties (keyed Treasure Rooms, Secret Rooms, or multi-curio pockets) justify breaking through.
const BOUNTY_BATTLE_COST: i32 = 225;

fn bounty_profit_profile(node: &TileNode, include_quest_value: bool) -> CurioProfitProfile {
    let mut prof = curio_profit_profile(node, include_quest_value);
    if node.content == TileContent::BattleAndTreasure {
        if node.curio.is_some() {
            if prof.rec_value > 0 {
                prof.rec_value += 80;
            }
            if prof.alt_value > 0 {
                prof.alt_value += 80;
            }
            if prof.bare_value > 0 {
                prof.bare_value += 65;
            }
            prof.is_treasure = true;
        } else {
            prof.bare_value = prof.bare_value.max(260);
            prof.is_treasure = true;
        }
    }
    prof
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

fn plan_bounty_raid(
    snap: &ExpeditionSnapshot,
    graph: &TileGraph,
    start_node: usize,
    loc: &GameLocalization,
) -> AutoRoutePlan {
    let (quest_targets, required_count, quest_desc) = identify_quest_targets(snap, graph);
    let (b_min, reachable_quests, effective_required, mut warnings) = compute_min_mandatory_battles(
        snap,
        graph,
        start_node,
        &quest_targets,
        required_count,
    );

    if required_count > 0 && effective_required == 0 {
        return empty_plan(
            PlanMode::BountyRaid,
            graph,
            start_node,
            false,
            false,
            "无法找到通往剩余任务目标的可行路径。".into(),
            warnings,
        );
    }

    let include_quest_value = required_count == 0;
    let shovels = snap.supply_count("shovel");
    let food = snap.supply_count("food");

    let non_battle_step_cost = |v: usize| -> i64 {
        let node = &graph.nodes[v];
        let mut cost = 4_i64;
        if v != start_node {
            match node.content {
                TileContent::Trap => cost += 12,
                TileContent::HungerCheck => cost += if food >= 4 { 24 } else { 110 },
                TileContent::Obstacle => cost += if shovels > 0 { 35 } else { 200 },
                _ => {}
            }
        }
        cost
    };

    let bounty_edge_cost = |_u: usize, v: usize| -> Option<i64> {
        let mut cost = non_battle_step_cost(v);
        if v != start_node && graph.nodes[v].content.has_battle() {
            cost += BOUNTY_BATTLE_COST as i64;
        }
        Some(cost)
    };

    let start_dijk = run_dijkstra(graph, start_node, bounty_edge_cost);

    // Collect optimistic profit candidates (anything unlockable with current inventory > 0)
    let mut skipped_no_supply = 0usize;
    let mut optimistic_profits: Vec<TargetSpec> = Vec::new();
    for (idx, n) in graph.nodes.iter().enumerate() {
        if start_dijk.dist[idx] == i64::MAX {
            continue;
        }
        let prof = bounty_profit_profile(n, include_quest_value);
        if prof.bare_value <= 0 && prof.rec_value <= 0 && prof.alt_value <= 0 {
            continue;
        }
        let mut val = prof.bare_value;
        let mut sup_id: Option<&'static str> = None;
        if let Some(s) = prof.rec_supply
            && prof.rec_value > val
            && snap.supply_count(s) > 0
        {
            val = prof.rec_value;
            sup_id = Some(s);
        } else if let Some(s) = prof.alt_supply
            && prof.alt_value > val
            && snap.supply_count(s) > 0
        {
            val = prof.alt_value;
            sup_id = Some(s);
        }

        if val <= 0 {
            skipped_no_supply += 1;
            continue;
        }

        let kind = if n.content == TileContent::SecretTreasure || n.is_secret {
            WaypointKind::SecretTreasure
        } else if n.curio.as_ref().is_some_and(|c| c.is_quest) || n.content.is_quest_content() {
            WaypointKind::Quest
        } else if prof.is_treasure {
            WaypointKind::Treasure
        } else {
            WaypointKind::Curio
        };

        optimistic_profits.push(TargetSpec {
            node: idx,
            kind,
            title: n
                .curio
                .as_ref()
                .map(|c| c.name.clone())
                .unwrap_or_else(|| n.content.label_zh().into()),
            detail: String::new(),
            value_score: val,
            recommended_supply: sup_id.map(str::to_string),
            recommended_supply_name: sup_id.map(|s| loc.supply_name(s)),
        });
    }

    if skipped_no_supply > 0 {
        warnings.push(format!(
            "已自动跳过 {} 处缺少对应安全补给的高风险奇物（避免徒手染病/流血/加压）。",
            skipped_no_supply
        ));
    }

    if required_count == 0 && optimistic_profits.is_empty() {
        return empty_plan(
            PlanMode::BountyRaid,
            graph,
            start_node,
            true,
            true,
            format!("{quest_desc}：任务目标已全部达成，周边无额外有效收益点，可直接返回城镇！"),
            warnings,
        );
    }

    // Merge optimistic loot values onto quest targets that share the same tile
    let mut quest_items = reachable_quests.clone();
    let quest_node_idx: HashMap<usize, usize> = quest_items
        .iter()
        .enumerate()
        .map(|(i, t)| (t.node, i))
        .collect();
    let mut extra_profits = Vec::new();
    for p in optimistic_profits {
        if let Some(&qi) = quest_node_idx.get(&p.node) {
            quest_items[qi].value_score += p.value_score;
        } else {
            extra_profits.push(p);
        }
    }

    let q = quest_items.len();
    let mut all_targets = Vec::with_capacity(q + extra_profits.len());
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
        dijks.push(run_dijkstra(graph, t.node, bounty_edge_cost));
    }

    // Assign up to 64 unique battle node bits for single-charge cleared-battle DP accounting
    let mut battle_bit_of: HashMap<usize, u64> = HashMap::new();
    for (nid, n) in graph.nodes.iter().enumerate() {
        if nid != start_node && n.content.has_battle() && battle_bit_of.len() < 64 {
            let bit = 1_u64 << battle_bit_of.len();
            battle_bit_of.insert(nid, bit);
        }
    }

    let mut pair_travel = vec![vec![i64::MAX; m_all + 1]; m_all + 1];
    let mut pair_bmask = vec![vec![0_u64; m_all + 1]; m_all + 1];
    for i in 0..=m_all {
        for j in 0..=m_all {
            if i == j {
                pair_travel[i][j] = 0;
                continue;
            }
            if dijks[i].dist[point_nodes[j]] == i64::MAX {
                continue;
            }
            if let Some(path) = dijks[i].reconstruct_path(point_nodes[i], point_nodes[j]) {
                let mut t_cost = 0_i64;
                let mut b_mask = 0_u64;
                let mut seen_leg = HashSet::new();
                for &nid in path.iter().skip(1) {
                    if seen_leg.insert(nid) {
                        t_cost += non_battle_step_cost(nid);
                        if let Some(&bit) = battle_bit_of.get(&nid) {
                            b_mask |= bit;
                        }
                    } else {
                        t_cost += 4;
                    }
                }
                pair_travel[i][j] = t_cost;
                pair_bmask[i][j] = b_mask;
            }
        }
    }

    let end_on_quest_only = snap.quest_type == "kill_boss" && q > 0;
    let mut candidate_orders: Vec<Vec<usize>> = Vec::new();

    if m_all > 0 && m_all <= 14 {
        let all_idx: Vec<usize> = (0..m_all).collect();
        candidate_orders.extend(solve_exact_bounty_dp(
            q,
            effective_required,
            end_on_quest_only,
            &all_idx,
            &all_targets,
            &pair_travel,
            &pair_bmask,
            &dijks,
            &point_nodes,
        ));
    } else if m_all > 14 {
        if q <= 13 {
            let mut p_indices: Vec<usize> = (q..m_all).collect();
            p_indices.sort_by_key(|&idx| {
                let val = all_targets[idx].value_score as i64;
                let approx_d = dijks[0].dist[point_nodes[idx + 1]].min(10_000);
                std::cmp::Reverse(val * 2 - approx_d)
            });
            p_indices.truncate(14 - q);
            let mut subset: Vec<usize> = (0..q).collect();
            subset.extend(p_indices);
            let subset_set: HashSet<usize> = subset.iter().copied().collect();
            let excluded: Vec<usize> = (q..m_all)
                .filter(|idx| !subset_set.contains(idx))
                .collect();
            let dp_orders = solve_exact_bounty_dp(
                q,
                effective_required,
                end_on_quest_only,
                &subset,
                &all_targets,
                &pair_travel,
                &pair_bmask,
                &dijks,
                &point_nodes,
            );
            for ord in dp_orders {
                if !excluded.is_empty() {
                    let polished = polish_bounty_order_with_extras(
                        &ord,
                        &excluded,
                        end_on_quest_only,
                        &all_targets,
                        &pair_travel,
                        &pair_bmask,
                    );
                    if polished != ord {
                        candidate_orders.push(polished);
                    }
                }
                candidate_orders.push(ord);
            }
        }

        if let Some(ins_order) = solve_bounty_insertion_large(
            q,
            effective_required,
            end_on_quest_only,
            &all_targets,
            &pair_travel,
            &pair_bmask,
            &dijks,
            &point_nodes,
        ) {
            candidate_orders.push(ins_order);
        }
    }

    // Assemble candidate tile paths: stateful cleared-tile stitched paths + SafeMaxProfit baseline
    let mut candidate_paths: Vec<Vec<usize>> = Vec::new();
    let mut seen_paths: HashSet<Vec<usize>> = HashSet::new();

    for order in &candidate_orders {
        if order.is_empty() && required_count > 0 {
            continue;
        }
        let stateful_path =
            stitch_bounty_node_path(start_node, order, &point_nodes, graph, shovels, food);
        if seen_paths.insert(stateful_path.clone()) {
            candidate_paths.push(stateful_path);
        }
        let static_path = stitch_node_path(start_node, order, &point_nodes, &dijks);
        if seen_paths.insert(static_path.clone()) {
            candidate_paths.push(static_path);
        }
    }

    // Guarantee invariant: BountyRaid never scores worse than the optimal 0-extra-battle SafeMaxProfit route
    let safe_baseline = plan_safe_max_profit(snap, graph, start_node, loc);
    if safe_baseline.feasible && safe_baseline.steps.len() > 1 {
        let safe_nodes: Vec<usize> = safe_baseline
            .steps
            .iter()
            .filter_map(|s| graph.index_of.get(&(s.area_id.clone(), s.tile_index)).copied())
            .collect();
        if !safe_nodes.is_empty() && seen_paths.insert(safe_nodes.clone()) {
            candidate_paths.push(safe_nodes);
        }
    }

    let quest_map: HashMap<usize, TargetSpec> = reachable_quests
        .iter()
        .map(|t| (t.node, t.clone()))
        .collect();

    let mut best_plan: Option<AutoRoutePlan> = None;
    for node_path in candidate_paths {
        if node_path.len() <= 1 && required_count > 0 {
            continue;
        }
        if required_count > 0 {
            let covered_q = node_path
                .iter()
                .filter(|nid| quest_map.contains_key(nid))
                .collect::<HashSet<_>>()
                .len();
            if covered_q < effective_required {
                continue;
            }
        }

        let allocated_specs = allocate_bounty_targets_on_path(
            snap,
            graph,
            start_node,
            &node_path,
            &quest_map,
            include_quest_value,
            loc,
        );
        let mut plan = build_auto_plan_from_path(
            snap,
            graph,
            PlanMode::BountyRaid,
            &node_path,
            &allocated_specs,
            &[],
            &quest_desc,
            warnings.clone(),
            loc,
        );
        plan.completed = required_count == 0;
        plan.extra_battles = plan.battles.saturating_sub(b_min);
        plan.net_score -= (plan.extra_battles as i32) * BOUNTY_BATTLE_COST;
        plan.summary = format_bounty_summary(&quest_desc, &plan);

        if required_count == 0 && plan.net_score <= 0 {
            continue;
        }

        let is_better = match &best_plan {
            None => true,
            Some(best) => {
                plan.net_score > best.net_score
                    || (plan.net_score == best.net_score
                        && (plan.battles < best.battles
                            || (plan.battles == best.battles
                                && plan.total_steps < best.total_steps)))
            }
        };
        if is_better {
            best_plan = Some(plan);
        }
    }

    best_plan.unwrap_or_else(|| {
        if required_count == 0 {
            empty_plan(
                PlanMode::BountyRaid,
                graph,
                start_node,
                true,
                true,
                format!("{quest_desc}：任务目标已达成，周边无值得破敌或顺路搜刮的高收益点，可直接返回城镇！"),
                warnings,
            )
        } else {
            empty_plan(
                PlanMode::BountyRaid,
                graph,
                start_node,
                false,
                false,
                "未能生成赏金攻坚路线。".into(),
                warnings,
            )
        }
    })
}

fn format_bounty_summary(quest_desc: &str, plan: &AutoRoutePlan) -> String {
    let backtrack_note = if plan.turnaround_count > 0 {
        format!("，含 {} 次走廊中途折返", plan.turnaround_count)
    } else {
        String::new()
    };
    let profit_stops = plan.waypoints.iter().filter(|w| w.value_score > 0).count();
    if plan.battles == 0 {
        format!(
            "{quest_desc} · 全程零战(无值得破敌目标) / 收割 {profit_stops} 处收益点 (预估 +{}) · 共 {} 步{backtrack_note}",
            plan.estimated_profit, plan.total_steps
        )
    } else if plan.extra_battles == 0 {
        format!(
            "{quest_desc} · 仅 {} 场必经战(拒打低收益架) / 收割 {profit_stops} 处收益点 (预估 +{}) · 共 {} 步{backtrack_note}",
            plan.battles, plan.estimated_profit, plan.total_steps
        )
    } else {
        format!(
            "{quest_desc} · 共 {} 战(含 {} 场重赏攻坚) / 收割 {profit_stops} 处收益点 (预估 +{}) · 共 {} 步{backtrack_note}",
            plan.battles, plan.extra_battles, plan.estimated_profit, plan.total_steps
        )
    }
}

/// Stitch waypoint sequence sequentially while treating already-traversed battles, obstacles, traps,
/// and hunger checks as cleared (`0` hazard penalty on re-entry/backtrack).
fn stitch_bounty_node_path(
    start_node: usize,
    order: &[usize],
    point_nodes: &[usize],
    graph: &TileGraph,
    shovels: i32,
    food: i32,
) -> Vec<usize> {
    let mut full = vec![start_node];
    let mut cleared: HashSet<usize> = HashSet::new();
    cleared.insert(start_node);
    let mut cur_node = start_node;

    for &target_idx in order {
        let goal_node = point_nodes[target_idx + 1];
        if goal_node == cur_node {
            continue;
        }
        let step_cost = |_u: usize, v: usize| -> Option<i64> {
            if cleared.contains(&v) {
                return Some(4);
            }
            let node = &graph.nodes[v];
            let mut c = 4_i64;
            if node.content.has_battle() {
                c += BOUNTY_BATTLE_COST as i64;
            }
            match node.content {
                TileContent::Trap => c += 12,
                TileContent::HungerCheck => c += if food >= 4 { 24 } else { 110 },
                TileContent::Obstacle => c += if shovels > 0 { 35 } else { 200 },
                _ => {}
            }
            Some(c)
        };
        let dijk = run_dijkstra(graph, cur_node, step_cost);
        if let Some(leg) = dijk.reconstruct_path(cur_node, goal_node) {
            for &nid in leg.iter().skip(1) {
                cleared.insert(nid);
                full.push(nid);
            }
            cur_node = goal_node;
        }
    }
    full
}

/// Allocate actual inventory supplies strictly across obstacles and curios visited on `node_path`.
fn allocate_bounty_targets_on_path(
    snap: &ExpeditionSnapshot,
    graph: &TileGraph,
    start_node: usize,
    node_path: &[usize],
    quest_map: &HashMap<usize, TargetSpec>,
    include_quest_value: bool,
    loc: &GameLocalization,
) -> Vec<TargetSpec> {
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

    // Reserve shovels for obstacles crossed along the path first
    if obstacles_on_path > 0
        && let Some(shovels) = remaining_supplies.get_mut("shovel")
    {
        let reserved = (obstacles_on_path as i32).min(*shovels).max(0);
        *shovels -= reserved;
    }

    struct VisitedLootNode {
        node: usize,
        order_pos: usize,
        prof: CurioProfitProfile,
    }

    let mut loot_nodes: Vec<VisitedLootNode> = unique_visited
        .iter()
        .enumerate()
        .filter_map(|(pos, &nid)| {
            let prof = bounty_profit_profile(&graph.nodes[nid], include_quest_value);
            if prof.bare_value > 0 || prof.rec_value > 0 || prof.alt_value > 0 {
                Some(VisitedLootNode {
                    node: nid,
                    order_pos: pos,
                    prof,
                })
            } else {
                None
            }
        })
        .collect();

    loot_nodes.sort_by(|a, b| {
        let gain_a = a.prof.rec_value.max(a.prof.alt_value) - a.prof.bare_value;
        let gain_b = b.prof.rec_value.max(b.prof.alt_value) - b.prof.bare_value;
        gain_b
            .cmp(&gain_a)
            .then_with(|| b.prof.rec_value.cmp(&a.prof.rec_value))
            .then_with(|| a.order_pos.cmp(&b.order_pos))
    });

    let mut allocated_loot: HashMap<usize, (i32, Option<&'static str>, CurioProfitProfile)> =
        HashMap::new();
    for ln in loot_nodes {
        let p = ln.prof;
        let mut chosen_val = p.bare_value;
        let mut chosen_supply: Option<&'static str> = None;

        if let Some(sup) = p.rec_supply
            && p.rec_value > chosen_val
            && remaining_supplies.get(sup).copied().unwrap_or(0) > 0
        {
            chosen_val = p.rec_value;
            chosen_supply = Some(sup);
        } else if let Some(sup) = p.alt_supply
            && p.alt_value > chosen_val
            && remaining_supplies.get(sup).copied().unwrap_or(0) > 0
        {
            chosen_val = p.alt_value;
            chosen_supply = Some(sup);
        }

        if chosen_val > 0 {
            if let Some(sup) = chosen_supply
                && let Some(cnt) = remaining_supplies.get_mut(sup)
            {
                *cnt -= 1;
            }
            allocated_loot.insert(ln.node, (chosen_val, chosen_supply, p));
        }
    }

    let mut specs = Vec::new();
    for &nid in &unique_visited {
        let node = &graph.nodes[nid];
        let fought_here = nid != start_node && node.content.has_battle();

        if let Some(qt_base) = quest_map.get(&nid) {
            let mut qt = qt_base.clone();
            if let Some(&(val, chosen_supply, _)) = allocated_loot.get(&nid) {
                qt.value_score += val;
                if qt.recommended_supply.is_none() {
                    qt.recommended_supply = chosen_supply.map(str::to_string);
                    qt.recommended_supply_name = chosen_supply.map(|s| loc.supply_name(s));
                }
                let loot_note = if let Some(sup) = chosen_supply {
                    format!("顺路使用{} · 收益 +{}", loc.supply_name(sup), val)
                } else {
                    format!("顺路搜刮 · 收益 +{}", val)
                };
                qt.detail = format!("{} · {}", qt.detail, loot_note);
            }
            specs.push(qt);
        } else if let Some(&(val, chosen_supply, prof)) = allocated_loot.get(&nid) {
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

            let prefix = if fought_here { "⚔ 破敌夺宝 · " } else { "" };
            let action = if let Some(sup) = chosen_supply {
                format!("使用{} · 预估收益 +{}", loc.supply_name(sup), val)
            } else if node.curio.as_ref().is_some_and(|c| c.is_quest) {
                format!("收集任务物品 · 收益 +{}", val)
            } else if node.content == TileContent::BattleAndTreasure && node.curio.is_none() {
                format!("清理宝库守军 · 预估收益 +{}", val)
            } else {
                format!("徒手安全交互 · 预估收益 +{}", val)
            };

            specs.push(TargetSpec {
                node: nid,
                kind,
                title,
                detail: format!("{prefix}{action}"),
                value_score: val,
                recommended_supply: chosen_supply.map(str::to_string),
                recommended_supply_name: chosen_supply.map(|s| loc.supply_name(s)),
            });
        }
    }

    specs
}

/// Exact Held-Karp bitmask DP for BountyRaid with cleared-battle bitmask tracking (`k <= 14`)
/// and battle-count-tier stratification so scarce-supply trade-offs across 0, 1, 2... extra battles are all evaluated.
#[allow(clippy::too_many_arguments)]
fn solve_exact_bounty_dp(
    q: usize,
    effective_required: usize,
    end_on_quest_only: bool,
    subset_indices: &[usize],
    all_targets: &[TargetSpec],
    pair_travel: &[Vec<i64>],
    pair_bmask: &[Vec<u64>],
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

    let pt_idx = |local: usize| -> usize {
        if local == 0 {
            0
        } else {
            subset_indices[local - 1] + 1
        }
    };

    let mut sub_cover = vec![vec![0_u32; k + 1]; k + 1];
    for (i, cover_row) in sub_cover.iter_mut().enumerate() {
        let pi = pt_idx(i);
        for (j, cell) in cover_row.iter_mut().enumerate().skip(1) {
            let pj = pt_idx(j);
            if pair_travel[pi][pj] < i64::MAX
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
    let mut dp_cost = vec![vec![inf; k]; num_masks];
    let mut dp_bmask = vec![vec![0_u64; k]; num_masks];
    let mut parent: Vec<Vec<Option<(usize, usize)>>> = vec![vec![None; k]; num_masks];

    let mut mask_value = vec![0_i64; num_masks];
    for mask in 1..num_masks {
        let lsb = mask.trailing_zeros() as usize;
        mask_value[mask] =
            mask_value[mask ^ (1 << lsb)] + all_targets[subset_indices[lsb]].value_score as i64;
    }

    for j in 0..k {
        let pj = pt_idx(j + 1);
        let t_cost = pair_travel[0][pj];
        if t_cost < inf {
            let bmask = pair_bmask[0][pj];
            let total_c = t_cost + (bmask.count_ones() as i64) * (BOUNTY_BATTLE_COST as i64);
            let mask = (sub_cover[0][j + 1] as usize) | (1 << j);
            if total_c < dp_cost[mask][j] {
                dp_cost[mask][j] = total_c;
                dp_bmask[mask][j] = bmask;
                parent[mask][j] = Some((0, usize::MAX));
            }
        }
    }

    for mask in 1..num_masks {
        for last in 0..k {
            let cur_cost = dp_cost[mask][last];
            if cur_cost >= inf {
                continue;
            }
            let cur_bmask = dp_bmask[mask][last];
            let p_last = pt_idx(last + 1);
            for next in 0..k {
                if (mask & (1 << next)) != 0 {
                    continue;
                }
                let p_next = pt_idx(next + 1);
                let leg_travel = pair_travel[p_last][p_next];
                if leg_travel >= inf {
                    continue;
                }
                let leg_bmask = pair_bmask[p_last][p_next];
                let new_battles = (leg_bmask & !cur_bmask).count_ones() as i64;
                let cand_cost = cur_cost + leg_travel + new_battles * (BOUNTY_BATTLE_COST as i64);
                let next_mask = mask | (sub_cover[last + 1][next + 1] as usize) | (1 << next);
                if cand_cost < dp_cost[next_mask][next] {
                    dp_cost[next_mask][next] = cand_cost;
                    dp_bmask[next_mask][next] = cur_bmask | leg_bmask;
                    parent[next_mask][next] = Some((mask, last));
                }
            }
        }
    }

    let quest_mask = if q > 0 { (1usize << q) - 1 } else { 0 };
    let last_limit = if end_on_quest_only { q } else { k };
    const MAX_TIER: usize = 8;
    let mut tier_buckets: Vec<Vec<(i64, usize, usize)>> = vec![Vec::new(); MAX_TIER + 1];

    for (mask, row) in dp_cost.iter().enumerate().skip(1) {
        if q > 0 && ((mask & quest_mask).count_ones() as usize) < effective_required {
            continue;
        }
        let val = mask_value[mask];
        for (last, &cost) in row.iter().enumerate().take(last_limit) {
            if cost < inf {
                let net = val - cost;
                if q == 0 && net <= -80 {
                    continue;
                }
                let tier = (dp_bmask[mask][last].count_ones() as usize).min(MAX_TIER);
                tier_buckets[tier].push((net, mask, last));
            }
        }
    }

    let mut selected_states: Vec<(i64, usize, usize)> = Vec::new();
    for bucket in &mut tier_buckets {
        bucket.sort_by_key(|a| std::cmp::Reverse(a.0));
        bucket.truncate(8);
        selected_states.extend(bucket.iter().copied());
    }
    selected_states.sort_by_key(|a| std::cmp::Reverse(a.0));

    let mut orders = Vec::new();
    let mut seen = HashSet::new();
    for (_, mut mask, mut last) in selected_states {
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

/// Greedily insert any remaining positive-EV targets excluded from the 14-target exact DP subset.
fn polish_bounty_order_with_extras(
    base_order: &[usize],
    excluded: &[usize],
    end_on_quest_only: bool,
    all_targets: &[TargetSpec],
    pair_travel: &[Vec<i64>],
    pair_bmask: &[Vec<u64>],
) -> Vec<usize> {
    let mut seq = base_order.to_vec();
    let mut remaining: Vec<usize> = excluded.to_vec();

    let eval_seq_net = |s: &[usize]| -> Option<i64> {
        let mut cleared_b = 0_u64;
        let mut cost = 0_i64;
        let mut cur_pt = 0usize;
        for &idx in s {
            let next_pt = idx + 1;
            let t = pair_travel[cur_pt][next_pt];
            if t == i64::MAX {
                return None;
            }
            let bm = pair_bmask[cur_pt][next_pt];
            let new_b = (bm & !cleared_b).count_ones() as i64;
            cost += t + new_b * (BOUNTY_BATTLE_COST as i64);
            cleared_b |= bm;
            cur_pt = next_pt;
        }
        let val: i64 = s.iter().map(|&idx| all_targets[idx].value_score as i64).sum();
        Some(val - cost)
    };

    while !remaining.is_empty() {
        let Some(base_net) = eval_seq_net(&seq) else {
            break;
        };
        let max_pos = if end_on_quest_only && !seq.is_empty() {
            seq.len() - 1
        } else {
            seq.len()
        };
        let mut best_ins: Option<(i64, usize, usize)> = None;
        for (r_pos, &cand) in remaining.iter().enumerate() {
            for pos in 0..=max_pos {
                let mut trial = seq.clone();
                trial.insert(pos, cand);
                if let Some(trial_net) = eval_seq_net(&trial) {
                    let gain = trial_net - base_net;
                    if gain > 0 && best_ins.is_none_or(|(bg, _, _)| gain > bg) {
                        best_ins = Some((gain, r_pos, pos));
                    }
                }
            }
        }
        let Some((_, r_pos, pos)) = best_ins else {
            break;
        };
        let cand = remaining.remove(r_pos);
        seq.insert(pos, cand);
    }

    seq
}

/// Large-map solver (`m_all > 14`) for BountyRaid: builds quest backbone under bounty weights
/// and iteratively inserts positive-EV bounty stops (accounting for already-cleared battles).
#[allow(clippy::too_many_arguments)]
fn solve_bounty_insertion_large(
    q: usize,
    effective_required: usize,
    end_on_quest_only: bool,
    all_targets: &[TargetSpec],
    pair_travel: &[Vec<i64>],
    pair_bmask: &[Vec<u64>],
    dijks: &[DijkstraResult],
    point_nodes: &[usize],
) -> Option<Vec<usize>> {
    let mut seq = if q == 0 {
        Vec::new()
    } else {
        let q_points = &point_nodes[..=q];
        let q_dijks = &dijks[..=q];
        let (q_pair, q_cover) = build_pairwise_tables(q_points, q_dijks);
        if q <= 15 {
            solve_exact_subset_tsp(q, effective_required, &q_pair, &q_cover)
                .into_iter()
                .next()?
        } else {
            solve_heuristic_subset_tsp(q, effective_required, &q_pair, q_dijks, q_points)
        }
    };

    let m_all = all_targets.len();
    let mut picked = vec![false; m_all];
    for &idx in &seq {
        picked[idx] = true;
    }

    let eval_seq_net = |s: &[usize]| -> Option<i64> {
        let mut cleared_b = 0_u64;
        let mut cost = 0_i64;
        let mut cur_pt = 0usize;
        for &idx in s {
            let next_pt = idx + 1;
            let t = pair_travel[cur_pt][next_pt];
            if t == i64::MAX {
                return None;
            }
            let bm = pair_bmask[cur_pt][next_pt];
            let new_b = (bm & !cleared_b).count_ones() as i64;
            cost += t + new_b * (BOUNTY_BATTLE_COST as i64);
            cleared_b |= bm;
            cur_pt = next_pt;
        }
        let val: i64 = s.iter().map(|&idx| all_targets[idx].value_score as i64).sum();
        Some(val - cost)
    };

    loop {
        let base_net = if seq.is_empty() {
            0
        } else {
            let Some(n) = eval_seq_net(&seq) else { break };
            n
        };
        let max_pos = if end_on_quest_only && !seq.is_empty() {
            seq.len() - 1
        } else {
            seq.len()
        };

        let mut best_ins: Option<(i64, Vec<usize>, usize)> = None;
        for (cand, &is_picked) in picked.iter().enumerate().skip(q) {
            if is_picked {
                continue;
            }
            for pos in 0..=max_pos {
                let mut trial = seq.clone();
                trial.insert(pos, cand);
                if let Some(trial_net) = eval_seq_net(&trial) {
                    let gain = trial_net - base_net;
                    if gain > 0 && best_ins.as_ref().is_none_or(|(bg, _, _)| gain > *bg) {
                        best_ins = Some((gain, vec![cand], pos));
                    }
                }
            }
        }

        // If no single target yields positive net gain, check multi-curio pockets sharing a blocking battle
        if best_ins.is_none() {
            let mut cur_cleared = 0_u64;
            let mut cur_pt = 0usize;
            for &idx in &seq {
                cur_cleared |= pair_bmask[cur_pt][idx + 1];
                cur_pt = idx + 1;
            }
            let mut pockets: HashMap<u64, Vec<usize>> = HashMap::new();
            for (cand, &is_picked) in picked.iter().enumerate().skip(q) {
                if is_picked {
                    continue;
                }
                let needed_b = pair_bmask[0][cand + 1] & !cur_cleared;
                if needed_b != 0 && needed_b.count_ones() <= 2 {
                    pockets.entry(needed_b).or_default().push(cand);
                }
            }
            for (_, mut group) in pockets {
                if group.len() < 2 {
                    continue;
                }
                group.sort_by_key(|&c| std::cmp::Reverse(all_targets[c].value_score));
                group.truncate(4);
                for pos in 0..=max_pos {
                    let mut trial = seq.clone();
                    for (offset, &c) in group.iter().enumerate() {
                        trial.insert(pos + offset, c);
                    }
                    if let Some(trial_net) = eval_seq_net(&trial) {
                        let gain = trial_net - base_net;
                        if gain > 0 && best_ins.as_ref().is_none_or(|(bg, _, _)| gain > *bg) {
                            best_ins = Some((gain, group.clone(), pos));
                        }
                    }
                }
            }
        }

        let Some((_, cands, pos)) = best_ins else {
            break;
        };
        for (offset, cand) in cands.into_iter().enumerate() {
            picked[cand] = true;
            seq.insert(pos + offset, cand);
        }
    }

    (!seq.is_empty()).then_some(seq)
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
    candidates: &[TargetSpec],
    _order: &[usize],
    quest_desc: &str,
    mut warnings: Vec<String>,
    loc: &GameLocalization,
) -> AutoRoutePlan {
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

    // 2. Build ordered waypoints for every candidate target touched along the path
    let cand_by_node: HashMap<usize, &TargetSpec> =
        candidates.iter().map(|c| (c.node, c)).collect();
    let mut visited_targets = HashSet::new();
    let mut waypoints = Vec::new();
    let mut gross_profit = 0_i32;

    for (step_idx, &nid) in node_path.iter().enumerate() {
        if let Some(spec) = cand_by_node.get(&nid)
            && visited_targets.insert(nid)
        {
            let (will_backtrack, return_room) = detect_post_stop_backtrack(&steps, step_idx);
            gross_profit += spec.value_score;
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
                value_score: spec.value_score,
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

    let mut seen_hazard_nodes = HashSet::new();
    let mut battles = 0usize;
    let mut obstacles = 0usize;
    let mut traps = 0usize;
    let mut hunger_checks = 0usize;
    let mut curios_collected = 0usize;

    for (step_idx, &nid) in node_path.iter().enumerate() {
        let n = &graph.nodes[nid];
        // Skip hazards on starting tile unless it's the only tile and already there
        if step_idx == 0 {
            if matches!(mode, PlanMode::SafeMaxProfit | PlanMode::BountyRaid)
                && visited_targets.contains(&nid)
            {
                curios_collected += 1;
            }
            continue;
        }
        if !seen_hazard_nodes.insert(nid) {
            continue;
        }
        if n.content.has_battle() {
            battles += 1;
        }
        match n.content {
            TileContent::Obstacle => obstacles += 1,
            TileContent::Trap => traps += 1,
            TileContent::HungerCheck => hunger_checks += 1,
            _ => {}
        }
        if matches!(mode, PlanMode::SafeMaxProfit | PlanMode::BountyRaid) {
            if cand_by_node.get(&nid).is_some_and(|c| c.value_score > 0) {
                curios_collected += 1;
            }
        } else if n.curio.is_some() {
            curios_collected += 1;
        }
    }

    // Supply usage summary
    let mut supply_counts: BTreeMap<String, usize> = BTreeMap::new();
    if obstacles > 0 {
        *supply_counts.entry("shovel".to_string()).or_insert(0) += obstacles;
    }
    if hunger_checks > 0 {
        *supply_counts.entry("food".to_string()).or_insert(0) += hunger_checks * 4;
    }
    for wp in &waypoints {
        if let Some(sup) = &wp.recommended_supply {
            *supply_counts.entry(sup.clone()).or_insert(0) += 1;
        }
    }

    let supplies_needed: Vec<SupplyUsage> = supply_counts
        .into_iter()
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

    // Exact net profit score for Mode 2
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
    let net_score = gross_profit - step_penalty - obstacle_penalty - trap_penalty - hunger_penalty;

    if obstacles > shovels_stock {
        let shovel_label = loc.supply_name("shovel");
        warnings.push(format!(
            "路线含 {} 处障碍物，背包仅有 {} 把{shovel_label}（徒手挖开将掉血加压）。",
            obstacles, shovels_stock
        ));
    }
    if hunger_checks * 4 > food_stock {
        let food_label = loc.supply_name("food");
        warnings.push(format!(
            "路线含 {} 处饥饿检定（约需 {} {food_label}），背包仅剩 {} 份。",
            hunger_checks,
            hunger_checks * 4,
            food_stock
        ));
    }

    let backtrack_note = if turnaround_count > 0 {
        format!("，含 {} 次走廊中途折返", turnaround_count)
    } else {
        String::new()
    };

    let profit_stops = waypoints.iter().filter(|w| w.value_score > 0).count();
    let summary = match mode {
        PlanMode::FastestQuest => format!(
            "{} · 共 {} 步 / {} 战 / {} 目标{}",
            quest_desc,
            total_steps,
            battles,
            waypoints.len(),
            backtrack_note
        ),
        PlanMode::SafeMaxProfit => {
            if battles == 0 {
                format!(
                    "{} · 全程零战斗 / 顺路收割 {} 处收益点 (预估 +{}) · 共 {} 步{}",
                    quest_desc,
                    profit_stops,
                    gross_profit,
                    total_steps,
                    backtrack_note
                )
            } else {
                format!(
                    "{} · 仅 {} 场必经战(零额外战斗) / 顺路收割 {} 处收益点 (预估 +{}) · 共 {} 步{}",
                    quest_desc,
                    battles,
                    profit_stops,
                    gross_profit,
                    total_steps,
                    backtrack_note
                )
            }
        }
        PlanMode::BountyRaid => format!(
            "{} · 共 {} 战 / 收割 {} 处收益点 (预估 +{}) · 共 {} 步{}",
            quest_desc, battles, profit_stops, gross_profit, total_steps, backtrack_note
        ),
    };

    let start = &steps[0];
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
        estimated_profit: gross_profit,
        net_score,
        supplies_needed,
        warnings,
    }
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
        estimated_profit: 0,
        net_score: 0,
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
