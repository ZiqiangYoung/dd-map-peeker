use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::Serialize;

use crate::game::catalog::{CurioRisk, OutcomeTone, curio_tactic_by_id};
use crate::game::localization::GameLocalization;

/// A discovered Darkest Dungeon save profile on disk.
#[derive(Debug, Clone, Serialize)]
pub struct ProfileCandidate {
    pub dir: PathBuf,
    pub label: String,
    pub in_expedition: bool,
    #[serde(skip)]
    pub modified: Option<SystemTime>,
    pub modified_unix: Option<u64>,
}

impl ProfileCandidate {
    pub fn epoch_secs(time: Option<SystemTime>) -> Option<u64> {
        time.and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_secs())
    }
}

/// Complete, strictly read-only snapshot of an active Darkest Dungeon expedition.
#[derive(Debug, Clone, Serialize)]
pub struct ExpeditionSnapshot {
    pub profile_label: String,
    pub profile_dir: PathBuf,
    pub is_demo: bool,
    pub dungeon_id: String,
    pub dungeon_name: String,
    pub difficulty: i32,
    pub difficulty_name: String,
    pub length: i32,
    pub length_name: String,
    pub quest_type: String,
    pub quest_type_name: String,
    pub goal_ids: Vec<String>,
    pub in_area: String,
    pub in_tile_index: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_room_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub retreat_room: Option<String>,
    #[serde(default)]
    pub hunger_room_buffer: i32,
    pub in_battle: bool,
    pub entrance_id: String,
    pub party: Vec<HeroInfo>,
    pub supplies: BTreeMap<String, SupplyStack>,
    pub extra_loot: Vec<LootItem>,
    pub map: DungeonMap,
    pub stats: ExpeditionStats,
    pub alerts: Vec<TacticalAlert>,
}

impl ExpeditionSnapshot {
    pub fn supply_count(&self, supply_id: &str) -> i32 {
        self.supplies.get(supply_id).map_or(0, |s| s.amount)
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct HeroInfo {
    pub id: i32,
    pub name: String,
    pub class_id: String,
    pub class_zh: String,
    /// Skin colour palette index (`0..=3` -> `A..=D`).
    pub colour_variation: u8,
    pub hp: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_hp: Option<f32>,
    pub stress: Option<f32>,
}

#[derive(Debug, Clone, Serialize)]
pub struct SupplyStack {
    pub id: String,
    pub name_zh: String,
    pub amount: i32,
}

#[derive(Debug, Clone, Serialize)]
pub struct LootItem {
    pub item_type: String,
    pub id: String,
    pub name_zh: String,
    pub amount: i32,
}

#[derive(Debug, Clone, Serialize)]
pub struct DungeonMap {
    pub width: i32,
    pub height: i32,
    pub bounds_w: f32,
    pub bounds_h: f32,
    pub min_x: f32,
    pub min_y: f32,
    pub areas: BTreeMap<String, Area>,
    /// Quick lookup from normalized grid coordinate `(gx, gy)` to `(area_id, tile_index)`.
    #[serde(skip)]
    pub coord_index: BTreeMap<(i32, i32), (String, usize)>,
}

impl DungeonMap {
    pub fn area(&self, id: &str) -> Option<&Area> {
        self.areas.get(id)
    }

    pub fn rooms(&self) -> impl Iterator<Item = &Area> {
        self.areas.values().filter(|a| a.kind == AreaKind::Room)
    }

    pub fn corridors(&self) -> impl Iterator<Item = &Area> {
        self.areas.values().filter(|a| a.kind == AreaKind::Corridor)
    }

    pub fn tile_graph(&self) -> TileGraph<'_> {
        let mut tiles = Vec::new();
        let mut offsets = HashMap::new();
        for area in self.areas.values().filter(|area| !area.tiles.is_empty()) {
            offsets.insert(area.id.as_str(), tiles.len());
            tiles.extend(area.tiles.iter().map(|tile| (area, tile)));
        }

        let mut adj = vec![Vec::new(); tiles.len()];
        let mut connect = |a: usize, b: usize| {
            if a != b {
                adj[a].push(b);
                adj[b].push(a);
            }
        };
        for area in self.areas.values() {
            let Some(&first) = offsets.get(area.id.as_str()) else {
                continue;
            };
            if area.kind == AreaKind::Corridor {
                let last = first + area.tiles.len() - 1;
                for node in first..last {
                    connect(node, node + 1);
                }
                if let Some((a, b)) = &area.endpoints {
                    for (node, room) in [(first, a), (last, b)] {
                        if let Some(&other) = offsets.get(room.as_str()) {
                            connect(node, other);
                        }
                    }
                }
            }
            for (pos, tile) in area.tiles.iter().enumerate() {
                if let Some(&other) = tile.door_to.as_deref().and_then(|id| offsets.get(id)) {
                    connect(first + pos, other);
                }
            }
        }
        for neighbors in &mut adj {
            neighbors.sort_unstable();
            neighbors.dedup();
        }
        TileGraph {
            tiles,
            adj,
            offsets,
        }
    }
}

/// Flattened undirected tile graph of a [`DungeonMap`] in canonical `(area, tile)` order.
#[derive(Debug, Clone)]
pub struct TileGraph<'a> {
    pub tiles: Vec<(&'a Area, &'a Tile)>,
    pub adj: Vec<Vec<usize>>,
    offsets: HashMap<&'a str, usize>,
}

impl TileGraph<'_> {
    /// Resolve the party's current tile node, falling back to the entrance tile.
    pub fn party_node(&self, snap: &ExpeditionSnapshot) -> Option<usize> {
        let resolve = |id: &str, index| {
            let &first = self.offsets.get(id)?;
            let area = snap.map.area(id)?;
            let pos = area.resolve_tile_pos(index);
            area.tiles.get(pos)?;
            Some(first + pos)
        };
        resolve(&snap.in_area, snap.in_tile_index)
            .or_else(|| resolve(&snap.entrance_id, Some(0)))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AreaKind {
    Room,
    Corridor,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Knowledge {
    Hidden,
    Unexplored,
    Scouted,
    Visited,
}

impl Knowledge {
    pub fn is_revealed(self) -> bool {
        matches!(self, Self::Scouted | Self::Visited)
    }

    pub fn from_code(code: i32) -> Self {
        match code {
            0 => Self::Hidden,
            1 => Self::Unexplored,
            2 => Self::Scouted,
            3 => Self::Visited,
            _ => Self::Unexplored,
        }
    }

    pub fn label_zh(self) -> &'static str {
        match self {
            Self::Hidden => "隐藏",
            Self::Unexplored => "未探",
            Self::Scouted => "已侦查",
            Self::Visited => "已访问",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum TileContent {
    Empty,
    Battle,
    BossBattle,
    Trap,
    Obstacle,
    EmptyRoom,
    BattleAndCurio,
    Curio,
    HungerCheck,
    SecretTreasure,
    BattleAndTreasure,
    QuestRoom,
    BattleAndQuestCurio,
    SecretEntrance,
    Unknown(i32),
}

impl TileContent {
    pub fn from_code(code: i32) -> Self {
        match code {
            0 => Self::Empty,
            1 => Self::Battle,
            2 => Self::BossBattle,
            3 => Self::Trap,
            4 => Self::Obstacle,
            5 => Self::EmptyRoom,
            6 => Self::BattleAndCurio,
            7 => Self::Curio,
            8 => Self::HungerCheck,
            9 => Self::SecretTreasure,
            10 => Self::BattleAndTreasure,
            11 => Self::QuestRoom,
            12 => Self::BattleAndQuestCurio,
            13 => Self::SecretEntrance,
            other => Self::Unknown(other),
        }
    }

    pub fn label_zh(self) -> &'static str {
        match self {
            Self::Empty => "空",
            Self::Battle => "战斗",
            Self::BossBattle => "Boss 战",
            Self::Trap => "陷阱",
            Self::Obstacle => "障碍物(需铲子)",
            Self::EmptyRoom => "空房间",
            Self::BattleAndCurio => "战斗 + 奇物",
            Self::Curio => "奇物",
            Self::HungerCheck => "饥饿检定",
            Self::SecretTreasure => "隐藏宝箱",
            Self::BattleAndTreasure => "战斗 + 宝箱",
            Self::QuestRoom => "任务房间",
            Self::BattleAndQuestCurio => "战斗 + 任务奇物",
            Self::SecretEntrance => "隐藏房间入口",
            Self::Unknown(_) => "未知事件",
        }
    }

    pub fn has_battle(self) -> bool {
        matches!(
            self,
            Self::Battle
                | Self::BossBattle
                | Self::BattleAndCurio
                | Self::BattleAndTreasure
                | Self::BattleAndQuestCurio
        )
    }

    pub fn is_boss(self) -> bool {
        matches!(self, Self::BossBattle)
    }

    pub fn can_have_curio(self) -> bool {
        matches!(
            self,
            Self::Curio
                | Self::BattleAndCurio
                | Self::SecretTreasure
                | Self::BattleAndTreasure
                | Self::QuestRoom
                | Self::BattleAndQuestCurio
        )
    }

    pub fn is_quest_content(self) -> bool {
        matches!(self, Self::QuestRoom | Self::BattleAndQuestCurio)
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct CurioOutcomeEntry {
    pub text: String,
    pub tone: OutcomeTone,
}

#[derive(Debug, Clone, Serialize)]
pub struct CurioInteraction {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub supply_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub supply_name: Option<String>,
    pub outcomes: Vec<CurioOutcomeEntry>,
}

#[derive(Debug, Clone, Serialize)]
pub struct CurioInfo {
    pub id: Option<String>,
    pub hash: i32,
    pub name: String,
    /// Official in-game curio flavor/description from `curios.string_table.xml` (when available).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    pub interactions: Vec<CurioInteraction>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quest_supply: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quest_supply_name: Option<String>,
    pub is_quest: bool,
    pub risk: CurioRisk,
}

impl CurioInfo {
    /// Keep the prop ID from the save even when it resolves to a catalog alias.
    pub fn from_catalog(id: &str, hash: i32, loc: &GameLocalization) -> Option<Self> {
        let def = curio_tactic_by_id(id)?;
        let description = loc.curio_description(id);
        let is_quest = def.risk == CurioRisk::Quest
            || description
                .as_deref()
                .is_some_and(|s| s.contains("任务目标"));
        let interactions = def
            .interactions
            .iter()
            .map(|row| CurioInteraction {
                supply_id: row.supply_id.map(str::to_owned),
                supply_name: row
                    .supply_id
                    .map(|s| loc.supply_name(s))
                    .or_else(|| row.trigger_label.map(str::to_owned)),
                outcomes: row
                    .outcomes
                    .iter()
                    .map(|outcome| CurioOutcomeEntry {
                        text: outcome.text.to_owned(),
                        tone: outcome.tone,
                    })
                    .collect(),
            })
            .collect();

        Some(Self {
            id: Some(id.to_owned()),
            hash,
            name: loc.curio_name(id),
            description,
            interactions,
            note: def.note.map(str::to_owned),
            quest_supply: def.quest_supply.map(str::to_owned),
            quest_supply_name: def.quest_supply.map(|s| loc.supply_name(s)),
            is_quest,
            risk: if is_quest { CurioRisk::Quest } else { def.risk },
        })
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct EnemyGroup {
    pub id: String,
    pub name: String,
    pub count: usize,
}

#[derive(Debug, Clone, Serialize)]
pub struct EncounterEnemy {
    /// Raw monster ID from the mash, including its tier.
    pub id: String,
    /// Canonical monster ID used for sprite lookup.
    pub sprite_id: String,
    pub name: String,
    /// Inclusive, one-based ranks from front (1) to back (4).
    pub rank_start: u8,
    pub rank_end: u8,
    pub size: u8,
}

#[derive(Debug, Clone, Serialize)]
pub struct EncounterInfo {
    /// Encounter source category: `"hall"`, `"room"`, `"boss"`, `"named"`, `"stall"`, `"trap"`.
    pub mash_type: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mash_index: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mash_name: Option<String>,
    /// Raw monster IDs in rank order (front -> back).
    pub monster_ids: Vec<String>,
    /// Individual enemies in front-to-back order, with occupied ranks.
    pub formation: Vec<EncounterEnemy>,
    /// Aggregated enemy groups preserving first-seen order.
    pub enemies: Vec<EnemyGroup>,
    /// Compact human-readable composition summary (e.g. `"真菌撕扯者 ×2、真菌炮台、老巫妪"`).
    pub summary: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum HungerRiskStatus {
    Active,
    Buffered,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct TileHungerRisk {
    pub status: HungerRiskStatus,
    pub min_rooms_to_reach: usize,
    pub buffer_on_arrival: i32,
}

#[derive(Debug, Clone, Serialize)]
pub struct Tile {
    pub index: usize,
    pub key: String,
    /// Exact normalized map coordinate (`mappos[0] - min_x`), preserving `.5` sub-tile precision.
    pub mx: f32,
    /// Exact normalized map coordinate (`mappos[1] - min_y`), preserving `.5` sub-tile precision.
    pub my: f32,
    pub gx: i32,
    pub gy: i32,
    pub knowledge: Knowledge,
    pub content: TileContent,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hunger_risk: Option<TileHungerRisk>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub is_boss: bool,
    pub curio: Option<CurioInfo>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub encounter: Option<EncounterInfo>,
    pub door_to: Option<String>,
}

impl Tile {
    pub fn is_active_hunger(&self) -> bool {
        self.hunger_risk
            .is_some_and(|risk| risk.status == HungerRiskStatus::Active)
    }

    pub fn is_unscouted_trap(&self) -> bool {
        self.content == TileContent::Trap && !self.knowledge.is_revealed()
    }

    pub fn is_boss_battle(&self) -> bool {
        self.content.has_battle()
            && (self.is_boss
                || self.content.is_boss()
                || self
                    .encounter
                    .as_ref()
                    .is_some_and(|e| e.mash_type == "boss"))
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct Area {
    pub id: String,
    pub kind: AreaKind,
    pub knowledge: Knowledge,
    /// True when Darkest Dungeon reversed this corridor's traversal direction (entered from `tile[len - 1]`).
    #[serde(default)]
    pub reversed: bool,
    pub is_secret: bool,
    pub is_entrance: bool,
    pub tiles: Vec<Tile>,
    /// For corridors: the two room IDs connected at tile0 and tileN.
    pub endpoints: Option<(String, String)>,
}

impl Area {
    /// Resolve a canonical tile index (or fallback position) to a valid slice index inside `self.tiles`.
    pub fn resolve_tile_pos(&self, tile_index: Option<usize>) -> usize {
        if self.tiles.is_empty() || self.kind == AreaKind::Room {
            return 0;
        }
        let Some(raw) = tile_index else {
            return if self.reversed {
                self.tiles.len() - 1
            } else {
                0
            };
        };
        self.tiles
            .iter()
            .position(|t| t.index == raw)
            .unwrap_or_else(|| raw.min(self.tiles.len() - 1))
    }

    /// Short display badge for rooms (e.g., `'A'`, `'*'`).
    pub fn room_badge(&self) -> char {
        if self.is_secret {
            '*'
        } else {
            self.id
                .chars()
                .nth(3)
                .map(|c| c.to_ascii_uppercase())
                .unwrap_or('R')
        }
    }

    /// Representative center grid position.
    pub fn center_pos(&self) -> (i32, i32) {
        if self.tiles.is_empty() {
            return (0, 0);
        }
        let mid = &self.tiles[self.tiles.len() / 2];
        (mid.gx, mid.gy)
    }

    pub fn has_quest_target(&self) -> bool {
        self.tiles.iter().any(|t| {
            t.content.is_quest_content() || t.curio.as_ref().is_some_and(|c| c.is_quest)
        })
    }

    pub fn has_secret_entrance(&self) -> bool {
        self.tiles
            .iter()
            .any(|t| t.content == TileContent::SecretEntrance)
    }

    pub fn has_battle(&self) -> bool {
        self.tiles.iter().any(|t| t.content.has_battle())
    }

    pub fn has_boss(&self) -> bool {
        self.tiles.iter().any(Tile::is_boss_battle)
    }

    pub fn has_obstacle(&self) -> bool {
        self.tiles
            .iter()
            .any(|t| t.content == TileContent::Obstacle)
    }

    pub fn has_hunger(&self) -> bool {
        self.tiles
            .iter()
            .any(|t| t.content == TileContent::HungerCheck)
    }

    pub fn has_trap(&self) -> bool {
        self.tiles.iter().any(|t| t.content == TileContent::Trap)
    }

    pub fn has_danger_curio(&self) -> bool {
        self.tiles
            .iter()
            .any(|t| t.curio.as_ref().is_some_and(|c| c.risk == CurioRisk::Danger))
    }

    pub fn is_notable(&self) -> bool {
        self.is_secret
            || self.is_entrance
            || self.has_quest_target()
            || self.has_secret_entrance()
            || self.has_battle()
            || self.has_obstacle()
            || self.has_hunger()
            || self.has_trap()
            || self.tiles.iter().any(|t| t.curio.is_some())
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct ObjectiveRef {
    pub area_id: String,
    pub tile_key: Option<String>,
    pub category: ObjectiveCategory,
    pub summary: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ObjectiveCategory {
    Quest,
    Secret,
    Boss,
    Battle,
    Obstacle,
    Hunger,
    Trap,
    DangerCurio,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct ExpeditionStats {
    pub total_rooms: usize,
    pub visited_rooms: usize,
    pub room_battles: usize,
    pub corridor_battles: usize,
    pub traps: usize,
    pub obstacles: usize,
    /// Hunger checks where even the fewest room entries exhaust the current buffer.
    pub hunger_checks: usize,
    #[serde(default)]
    pub buffered_hunger_checks: usize,
    pub curios_total: usize,
    pub quest_objectives: Vec<ObjectiveRef>,
    pub secret_locations: Vec<ObjectiveRef>,
    pub battles_list: Vec<ObjectiveRef>,
    pub obstacles_list: Vec<ObjectiveRef>,
    pub hunger_list: Vec<ObjectiveRef>,
    pub traps_list: Vec<ObjectiveRef>,
    pub danger_curios: Vec<ObjectiveRef>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AlertSeverity {
    Critical,
    Warning,
    Info,
}

#[derive(Debug, Clone, Serialize)]
pub struct TacticalAlert {
    pub severity: AlertSeverity,
    pub message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub short_message: Option<String>,
    pub target_area: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_tile_key: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::AreaKind;
    use crate::game::demo::build_demo_expedition;

    #[test]
    fn tile_graph_connects_corridors_endpoints_and_secret_doors() {
        let mut snap = build_demo_expedition();
        // Exercise endpoint links independently of duplicate doorway links.
        let corridor = snap.map.areas.get_mut("cr_i").unwrap();
        corridor.tiles.first_mut().unwrap().door_to = None;
        corridor.tiles.last_mut().unwrap().door_to = None;

        let graph = snap.map.tile_graph();
        assert_eq!(graph.adj.len(), graph.tiles.len());
        for (i, neighbors) in graph.adj.iter().enumerate() {
            assert!(neighbors.windows(2).all(|pair| pair[0] < pair[1]));
            for &j in neighbors {
                assert_ne!(i, j);
                assert!(graph.adj[j].contains(&i), "missing reverse edge {j} -> {i}");
            }
        }

        let node = |area: &str, index| {
            graph
                .tiles
                .iter()
                .position(|(a, t)| a.id == area && t.index == index)
                .unwrap_or_else(|| panic!("missing {area}[{index}]"))
        };
        let hall = |i| node("cr_i", i);
        assert!(graph.adj[hall(0)].contains(&node("rm_c", 0)));
        for i in 0..5 {
            assert!(graph.adj[hall(i)].contains(&hall(i + 1)));
        }
        assert!(graph.adj[hall(5)].contains(&node("rm_i", 0)));
        assert_eq!(graph.adj[node("sec0", 0)], [hall(3)]);
        assert!(
            graph
                .tiles
                .iter()
                .any(|(a, _)| a.kind == AreaKind::Room && a.is_secret)
        );
    }

    #[test]
    fn party_node_resolves_sparse_indices_and_falls_back_to_entrance() {
        let mut snap = build_demo_expedition();
        let locate = |snap: &crate::game::model::ExpeditionSnapshot| {
            let graph = snap.map.tile_graph();
            graph.party_node(snap).map(|i| {
                let (area, tile) = graph.tiles[i];
                (area.id.clone(), tile.index)
            })
        };
        assert_eq!(locate(&snap), Some(("rm_b".into(), 0)));

        snap.in_area = "cr_b".into();
        snap.in_tile_index = None;
        let corridor = snap.map.areas.get_mut("cr_b").unwrap();
        corridor.reversed = true;
        for (i, t) in corridor.tiles.iter_mut().enumerate() {
            t.index = 100 + 3 * i;
        }
        assert_eq!(locate(&snap), Some(("cr_b".into(), 115)));

        snap.in_tile_index = Some(106);
        assert_eq!(locate(&snap), Some(("cr_b".into(), 106)));

        let entrance = Some((snap.entrance_id.clone(), 0));
        snap.map.areas.get_mut("cr_b").unwrap().tiles.clear();
        assert_eq!(locate(&snap), entrance);

        snap.in_area = "missing".into();
        assert_eq!(locate(&snap), entrance);
    }
}
