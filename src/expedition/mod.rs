pub mod analyze;
pub mod decode;
pub mod demo;
pub mod graph;
pub mod plan;

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::data::curios::{CurioRisk, OutcomeTone, curio_by_id, is_treasure_curio};
use crate::data::encounters::{Encounter, EncounterKind};
use crate::data::locale::Locale;

/// Canonical 0-based tile address (`map.areas[area].tiles[tile]`).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct TilePos {
    pub area: String,
    pub tile: usize,
}

impl TilePos {
    pub fn new(area: impl Into<String>, tile: usize) -> Self {
        Self {
            area: area.into(),
            tile,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LabeledId {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LabeledLevel {
    pub level: i32,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Quest {
    pub kind: String,
    pub name: String,
    pub goals: Vec<String>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct RoomProgress {
    pub visited: usize,
    pub total: usize,
}

/// Complete, normalized, strictly read-only domain model of an active expedition.
#[derive(Debug, Clone, Serialize)]
pub struct Expedition {
    /// Deterministic topology identity key for camera reset detection across expeditions.
    pub key: String,
    pub is_demo: bool,
    pub dungeon: LabeledId,
    pub quest: Quest,
    pub difficulty: LabeledLevel,
    pub length: LabeledLevel,
    pub entrance: String,
    pub party_pos: TilePos,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub retreat_room: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_room: Option<String>,
    pub hunger_buffer: i32,
    pub in_battle: bool,
    pub party: Vec<Hero>,
    pub supplies: BTreeMap<String, ItemStack>,
    pub loot: Vec<LootStack>,
    pub map: DungeonMap,
    pub progress: RoomProgress,
    pub alerts: Vec<Alert>,
}

impl Expedition {
    pub fn supply_count(&self, id: &str) -> i32 {
        self.supplies.get(id).map_or(0, |s| s.amount)
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct Hero {
    pub id: i32,
    pub name: String,
    pub class_id: String,
    pub class_name: String,
    /// Skin colour palette index (`0..=3` -> `A..=D`).
    pub skin: u8,
    pub hp: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_hp: Option<f32>,
    pub stress: Option<f32>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ItemStack {
    pub id: String,
    pub name: String,
    pub amount: i32,
}

#[derive(Debug, Clone, Serialize)]
pub struct LootStack {
    pub kind: String,
    pub id: String,
    pub name: String,
    pub amount: i32,
}

#[derive(Debug, Clone, Serialize)]
pub struct DungeonMap {
    pub areas: BTreeMap<String, Area>,
}

impl DungeonMap {
    pub fn area(&self, id: &str) -> Option<&Area> {
        self.areas.get(id)
    }

    pub fn tile(&self, pos: &TilePos) -> Option<&Tile> {
        self.areas.get(&pos.area)?.tiles.get(pos.tile)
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
pub struct CurioOutcome {
    pub text: String,
    pub tone: OutcomeTone,
}

#[derive(Debug, Clone, Serialize)]
pub struct CurioInteraction {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub supply_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub supply_name: Option<String>,
    pub outcomes: Vec<CurioOutcome>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Curio {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    pub hash: i32,
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    pub interactions: Vec<CurioInteraction>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub quest_supply: Option<String>,
    pub is_quest: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub is_treasure: bool,
    pub risk: CurioRisk,
}

impl Curio {
    pub fn from_catalog(id: &str, hash: i32, loc: &Locale) -> Option<Self> {
        let def = curio_by_id(id)?;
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
                    .map(|outcome| CurioOutcome {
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
            is_quest,
            is_treasure: is_treasure_curio(id),
            risk: if is_quest { CurioRisk::Quest } else { def.risk },
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum HungerStatus {
    Active,
    Buffered,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct TileHunger {
    pub status: HungerStatus,
    pub min_rooms: usize,
    pub buffer_on_arrival: i32,
}

#[derive(Debug, Clone, Serialize)]
pub struct Tile {
    /// Exact normalized map X coordinate (`mappos[0] - min_x`), preserving `.5` sub-tile precision.
    pub x: f32,
    /// Exact normalized map Y coordinate (`mappos[1] - min_y`), preserving `.5` sub-tile precision.
    pub y: f32,
    pub knowledge: Knowledge,
    pub content: TileContent,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub is_boss: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub is_quest_target: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hunger: Option<TileHunger>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub curio: Option<Curio>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub encounter: Option<Encounter>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub door_to: Option<String>,
}

impl Tile {
    pub fn is_boss_battle(&self) -> bool {
        self.content.has_battle()
            && (self.is_boss
                || self.content.is_boss()
                || self
                    .encounter
                    .as_ref()
                    .is_some_and(|e| e.kind == EncounterKind::Boss))
    }

    pub fn is_active_hunger(&self) -> bool {
        self.hunger
            .is_some_and(|risk| risk.status == HungerStatus::Active)
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct Area {
    pub id: String,
    pub kind: AreaKind,
    pub knowledge: Knowledge,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub reversed: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub is_secret: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub is_entrance: bool,
    pub tiles: Vec<Tile>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub endpoints: Option<(String, String)>,
}

impl Area {
    pub fn has_boss(&self) -> bool {
        self.tiles.iter().any(Tile::is_boss_battle)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AlertSeverity {
    Critical,
    Warning,
    Info,
}

#[derive(Debug, Clone, Serialize)]
pub struct Alert {
    pub severity: AlertSeverity,
    pub chip: String,
    pub detail: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target: Option<TilePos>,
}
