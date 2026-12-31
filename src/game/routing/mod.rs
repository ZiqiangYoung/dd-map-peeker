pub mod curio_loot;

use std::collections::{BTreeMap, HashMap};

use serde::{Deserialize, Serialize};

use super::model::{AreaKind, DungeonMap, ExpeditionSnapshot, Knowledge, TileContent};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[repr(usize)]
#[serde(rename_all = "snake_case")]
pub enum PlanMode {
    FastestQuest = 0,
    SafeMaxProfit = 1,
    BountyRaid = 2,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TileRef {
    pub area_id: String,
    pub tile_index: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum TileAction {
    Objective {
        tile: TileRef,
    },
    Curio {
        tile: TileRef,
        supply: Option<String>,
    },
}

#[derive(Debug, Clone, Serialize)]
pub struct RoutePlan {
    pub path: Vec<TileRef>,
    pub actions: Vec<TileAction>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MapNode {
    pub tile: TileRef,
    pub is_room: bool,
    pub is_secret: bool,
    pub is_entrance: bool,
    pub knowledge: Knowledge,
    pub content: TileContent,
    pub is_boss: bool,
    pub curio_id: Option<String>,
    pub curio_is_quest: bool,
    pub curio_quest_supply: Option<String>,
    pub encounter_monster_ids: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MapTopology {
    pub nodes: Vec<MapNode>,
    pub adj: Vec<Vec<usize>>,
}

impl MapTopology {
    pub fn from_map(map: &DungeonMap) -> Self {
        let mut nodes = Vec::new();
        let mut offsets = HashMap::new();
        for area in map.areas.values().filter(|area| !area.tiles.is_empty()) {
            offsets.insert(area.id.as_str(), nodes.len());
            for tile in &area.tiles {
                let curio = tile.curio.as_ref();
                nodes.push(MapNode {
                    tile: TileRef {
                        area_id: area.id.clone(),
                        tile_index: tile.index,
                    },
                    is_room: area.kind == AreaKind::Room,
                    is_secret: area.is_secret,
                    is_entrance: area.is_entrance,
                    knowledge: tile.knowledge,
                    content: tile.content,
                    is_boss: tile.is_boss_battle(),
                    curio_id: curio.and_then(|c| c.id.clone()),
                    curio_is_quest: curio.is_some_and(|c| c.is_quest),
                    curio_quest_supply: curio.and_then(|c| c.quest_supply.clone()),
                    encounter_monster_ids: tile
                        .encounter
                        .as_ref()
                        .map(|encounter| encounter.monster_ids.clone())
                        .unwrap_or_default(),
                });
            }
        }

        let mut adj = vec![Vec::new(); nodes.len()];
        let mut connect = |a: usize, b: usize| {
            if a != b {
                adj[a].push(b);
                adj[b].push(a);
            }
        };
        for area in map.areas.values() {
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
        Self { nodes, adj }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QuestGoal {
    pub dungeon_id: String,
    pub difficulty: i32,
    pub length: i32,
    pub quest_type: String,
    pub goal_ids: Vec<String>,
}

impl QuestGoal {
    pub fn from_snapshot(snap: &ExpeditionSnapshot) -> Self {
        Self {
            dungeon_id: snap.dungeon_id.clone(),
            difficulty: snap.difficulty,
            length: snap.length,
            quest_type: snap.quest_type.clone(),
            goal_ids: snap.goal_ids.clone(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PartyPosition {
    pub current: Option<TileRef>,
    pub entrance_id: String,
    pub last_room_id: Option<String>,
    pub retreat_room: Option<String>,
}

impl PartyPosition {
    pub fn from_snapshot(snap: &ExpeditionSnapshot) -> Self {
        let resolve = |id: &str, index| {
            let area = snap.map.area(id)?;
            let tile = area.tiles.get(area.resolve_tile_pos(index))?;
            Some(TileRef {
                area_id: area.id.clone(),
                tile_index: tile.index,
            })
        };
        Self {
            current: resolve(&snap.in_area, snap.in_tile_index)
                .or_else(|| resolve(&snap.entrance_id, Some(0))),
            entrance_id: snap.entrance_id.clone(),
            last_room_id: snap.last_room_id.clone(),
            retreat_room: snap.retreat_room.clone(),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct HeroVitals {
    pub class_id: String,
    pub hp: Option<f32>,
    pub max_hp: Option<f32>,
    pub stress: Option<f32>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PartyState {
    pub supplies: BTreeMap<String, i32>,
    pub loot_slots: usize,
    pub in_battle: bool,
    pub heroes: Vec<HeroVitals>,
}

impl PartyState {
    pub fn from_snapshot(snap: &ExpeditionSnapshot) -> Self {
        Self {
            supplies: snap
                .supplies
                .iter()
                .map(|(id, stack)| (id.clone(), stack.amount))
                .collect(),
            loot_slots: snap.extra_loot.len(),
            in_battle: snap.in_battle,
            heroes: snap
                .party
                .iter()
                .map(|hero| HeroVitals {
                    class_id: hero.class_id.clone(),
                    hp: hero.hp,
                    max_hp: hero.max_hp,
                    stress: hero.stress,
                })
                .collect(),
        }
    }
}

pub type PlanFn = fn(&MapTopology, &QuestGoal, &PartyPosition, &PartyState) -> Option<RoutePlan>;

const PLANNERS: [PlanFn; 3] = [plan_fastest_quest, plan_safe_max_profit, plan_bounty_raid];

impl PlanMode {
    pub fn planner(self) -> PlanFn {
        PLANNERS[self as usize]
    }
}

fn plan_fastest_quest(
    _topology: &MapTopology,
    _quest: &QuestGoal,
    _position: &PartyPosition,
    _party: &PartyState,
) -> Option<RoutePlan> {
    None
}

fn plan_safe_max_profit(
    _topology: &MapTopology,
    _quest: &QuestGoal,
    _position: &PartyPosition,
    _party: &PartyState,
) -> Option<RoutePlan> {
    None
}

fn plan_bounty_raid(
    _topology: &MapTopology,
    _quest: &QuestGoal,
    _position: &PartyPosition,
    _party: &PartyState,
) -> Option<RoutePlan> {
    None
}
