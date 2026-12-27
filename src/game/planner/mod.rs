use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::game::graph::DungeonGraph;
use crate::game::localization::GameLocalization;
use crate::game::mash::encounter_matches_kill_goal;
use crate::game::model::{CurioInfo, ExpeditionSnapshot, Knowledge, TileContent};

mod access;
mod eval;
mod loot;
mod modes;
mod routing;
mod supply;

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

/// Plan a route with the bundled localization.
pub fn compute_auto_plan(snap: &ExpeditionSnapshot, mode: PlanMode) -> Option<AutoRoutePlan> {
    compute_auto_plan_with_loc(snap, mode, &GameLocalization::fallback_only())
}

/// An empty map has no standing tile and therefore no route.
pub fn compute_auto_plan_with_loc(
    snap: &ExpeditionSnapshot,
    mode: PlanMode,
    loc: &GameLocalization,
) -> Option<AutoRoutePlan> {
    let ctx = PlannerContext::new(snap);
    let start = ctx.graph.resolve_snapshot_start(snap)?;
    Some(modes::plan(&ctx, start, mode, loc))
}

/// Fixed-point quantities used by the loot tables.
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

    fn add(self, rhs: Self) -> Self {
        Self {
            heirloom: self.heirloom + rhs.heirloom,
            wealth: self.wealth + rhs.wealth,
        }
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
}

struct PlannerContext<'a> {
    snap: &'a ExpeditionSnapshot,
    graph: DungeonGraph<'a>,
    nodes: Vec<NodeMeta<'a>>,
}

struct NodeMeta<'a> {
    is_secret: bool,
    knowledge: Knowledge,
    content: TileContent,
    is_boss: bool,
    curio: Option<&'a CurioInfo>,
    profile: CurioYieldProfile,
    encounter_summary: Option<&'a str>,
}

impl<'a> PlannerContext<'a> {
    fn new(snap: &'a ExpeditionSnapshot) -> Self {
        let graph = DungeonGraph::from_map(&snap.map);
        let tables = loot::LootTables::new(snap);
        let nodes = graph
            .nodes
            .iter()
            .map(|id| {
                let area = &snap.map.areas[id.area_id];
                let tile = &area.tiles[id.vec_pos];
                NodeMeta {
                    is_secret: area.is_secret,
                    knowledge: tile.knowledge,
                    content: tile.content,
                    is_boss: tile.is_boss_battle()
                        || (tile.content.has_battle()
                            && tile.encounter.as_ref().is_some_and(|e| {
                                encounter_matches_kill_goal(&e.monster_ids, &snap.goal_ids)
                            })),
                    curio: tile.curio.as_ref(),
                    profile: tables.profile(tile.content, tile.curio.as_ref()),
                    encounter_summary: tile.encounter.as_ref().map(|e| e.summary.as_str()),
                }
            })
            .collect();
        Self { snap, graph, nodes }
    }

    fn is_unscouted_trap(&self, node: usize) -> bool {
        let n = &self.nodes[node];
        n.content == TileContent::Trap && !n.knowledge.is_revealed()
    }

    fn has_combat_hazard(&self, node: usize) -> bool {
        self.nodes[node].content.has_battle() || self.is_unscouted_trap(node)
    }

    fn is_obstacle(&self, node: usize) -> bool {
        self.nodes[node].content == TileContent::Obstacle
    }

    /// Only credit units for a selected material interaction.
    fn bounty_loot_units(&self, node: usize) -> usize {
        let n = &self.nodes[node];
        if self.graph.nodes[node].is_room || n.is_secret || n.content == TileContent::SecretTreasure
        {
            2
        } else {
            1
        }
    }
}

struct TargetSpec {
    kind: WaypointKind,
    title: String,
    detail: String,
    recommended_supply: Option<String>,
}

type QuestMap = HashMap<usize, TargetSpec>;

/// Nested quotas may overlap. A parent includes both the loot and the cost
/// of all its descendants, while siblings have disjoint node sets.
#[derive(Debug, Clone)]
struct BranchQuota {
    nodes: Vec<usize>,
    required: usize,
}

impl CurioOutcome {
    fn is_actionable(self) -> bool {
        self.loot != LootUnits::ZERO
    }

    fn routing_weight(self) -> i64 {
        (1000 * self.loot.heirloom + 100 * self.loot.wealth) / LootUnits::SCALE
    }
}

impl CurioYieldProfile {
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
}
