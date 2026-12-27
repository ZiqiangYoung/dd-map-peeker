use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;

use crate::dson::{DsonValue, parse_file};
use crate::error::{PeekerError, Result};
use crate::game::catalog::{CurioRisk, OutcomeTone};
use crate::game::discovery::make_profile_label;
use crate::game::hunger::annotate_map_hunger_risk;
use crate::game::localization::GameLocalization;
use crate::game::mash::{MashCatalog, encounter_matches_kill_goal, mash_name_matches_kill_goal};
use crate::game::model::{
    AlertSeverity, Area, AreaKind, CurioInfo, CurioInteraction, CurioOutcomeEntry, DungeonMap,
    ExpeditionSnapshot, ExpeditionStats, HeroInfo, HungerRiskStatus, Knowledge, LootItem,
    ObjectiveCategory, ObjectiveRef, SupplyStack, TacticalAlert, Tile, TileContent,
};

/// Strictly read-only loader using built-in fallback localization and no local mash tables.
/// Prefer [`load_expedition_with_loc_and_mash`] whenever game data is available.
pub fn load_expedition(profile_dir: &Path) -> Result<ExpeditionSnapshot> {
    let loc = GameLocalization::fallback_only();
    let mash = MashCatalog::empty();
    load_expedition_with_loc_and_mash(profile_dir, &loc, &mash)
}

/// Strictly read-only loader using `loc` and no local mash tables.
pub fn load_expedition_with_loc(
    profile_dir: &Path,
    loc: &GameLocalization,
) -> Result<ExpeditionSnapshot> {
    let mash = MashCatalog::empty();
    load_expedition_with_loc_and_mash(profile_dir, loc, &mash)
}

/// Strictly read-only loader that parses Darkest Dungeon's binary save files
/// in `profile_dir` into a rich `ExpeditionSnapshot` localized with `loc`
/// and enriched with predicted enemy encounters from `mash`.
pub fn load_expedition_with_loc_and_mash(
    profile_dir: &Path,
    loc: &GameLocalization,
    mash: &MashCatalog,
) -> Result<ExpeditionSnapshot> {
    let map_path = profile_dir.join("persist.map.json");
    if !map_path.is_file() {
        return Err(PeekerError::NotInExpedition(profile_dir.to_path_buf()));
    }
    let raid_path = profile_dir.join("persist.raid.json");

    let map_doc = parse_file(&map_path)?;
    let raid_doc = if raid_path.is_file() {
        parse_file(&raid_path).ok()
    } else {
        None
    };
    load_expedition_from_docs(profile_dir, &map_doc, raid_doc.as_ref(), loc, mash)
}

fn load_expedition_from_docs(
    profile_dir: &Path,
    map_doc: &DsonValue,
    raid_doc: Option<&DsonValue>,
    loc: &GameLocalization,
    mash: &MashCatalog,
) -> Result<ExpeditionSnapshot> {
    let mp = map_doc
        .get_path(&["base_root", "map"])
        .ok_or(PeekerError::InvalidSaveStructure("base_root.map"))?;
    let dyn_areas = mp
        .get_path(&["static_dynamic", "areas"])
        .and_then(DsonValue::as_object)
        .ok_or(PeekerError::InvalidSaveStructure(
            "map.static_dynamic.areas",
        ))?;
    let sta_areas = mp
        .get_path(&["static_dynamic", "static_save", "base_root", "areas"])
        .and_then(DsonValue::as_object)
        .ok_or(PeekerError::InvalidSaveStructure(
            "map.static_dynamic.static_save.base_root.areas",
        ))?;

    let raid_root = raid_doc.and_then(|d| d.get("base_root"));
    let ri = raid_root.and_then(|r| r.get("raid_instance"));

    let dungeon_id = ri
        .and_then(|v| v.get("dungeon"))
        .and_then(DsonValue::as_str)
        .unwrap_or("unknown")
        .to_string();
    let quest_type = ri
        .and_then(|v| v.get("type"))
        .and_then(DsonValue::as_str)
        .unwrap_or("unknown")
        .to_string();
    let difficulty = ri
        .and_then(|v| v.get("difficulty"))
        .and_then(DsonValue::as_i32)
        .unwrap_or(0);
    let length = ri
        .and_then(|v| v.get("length"))
        .and_then(DsonValue::as_i32)
        .unwrap_or(0);
    let goal_ids = ri
        .and_then(|v| v.get("goal_ids"))
        .map(DsonValue::as_string_vec)
        .unwrap_or_default();

    let entrance_id = mp
        .get("entrance_id")
        .and_then(DsonValue::as_str)
        .unwrap_or("rm_a")
        .to_string();
    let final_room_id = mp
        .get("final_room_id")
        .and_then(DsonValue::as_str)
        .map(str::trim)
        .filter(|id| !matches!(*id, "" | "none" | "0x00000000"));
    let in_area = raid_root
        .and_then(|r| r.get("in_area"))
        .and_then(DsonValue::as_str)
        .unwrap_or(&entrance_id)
        .to_string();
    let raw_areatile = raid_root
        .and_then(|r| r.get("areatile"))
        .and_then(DsonValue::as_i32)
        .and_then(|v| usize::try_from(v).ok());
    let last_room_id = raid_root
        .and_then(|r| r.get("last_room_id"))
        .and_then(DsonValue::as_str)
        .filter(|s| !s.is_empty() && *s != "none")
        .map(str::to_string);
    let retreat_room = raid_root
        .and_then(|r| r.get_path(&["party", "retreat_room"]))
        .and_then(DsonValue::as_str)
        .filter(|s| !s.is_empty() && *s != "none")
        .map(str::to_string);
    let hunger_room_buffer = raid_root
        .and_then(|r| r.get_path(&["party", "hunger_room_buffer"]))
        .and_then(DsonValue::as_i32)
        .or_else(|| {
            raid_root
                .and_then(|r| r.get_path(&["party", "inventory", "hunger_room_buffer"]))
                .and_then(DsonValue::as_i32)
        })
        .unwrap_or(0);
    let in_battle = raid_root
        .and_then(|r| r.get("inbattle"))
        .and_then(DsonValue::as_bool)
        .unwrap_or(false);

    let tracker_hints = load_tracker_hints(profile_dir, loc);
    let (curio_lookup, _quest_hashes) =
        resolve_curios(dyn_areas, &quest_type, &goal_ids, &tracker_hints, loc);

    let party_ids = raid_root
        .and_then(|r| r.get_path(&["party", "heroes"]))
        .and_then(DsonValue::as_i32_slice)
        .unwrap_or(&[]);
    let party = load_party_info(profile_dir, party_ids, loc);

    let (supplies, extra_loot) = extract_inventory(raid_root, loc);

    let mut map = build_dungeon_map(
        sta_areas,
        dyn_areas,
        &entrance_id,
        &curio_lookup,
        &dungeon_id,
        difficulty,
        &goal_ids,
        loc,
        mash,
    )?;
    // Only use the final room if the entire map lacks stronger Boss evidence.
    let kill_quest =
        quest_type.starts_with("kill_") || goal_ids.iter().any(|g| g.starts_with("kill_"));
    if kill_quest
        && let Some(id) = final_room_id
        && !map.areas.values().any(Area::has_boss)
        && let Some(room) = map.areas.get_mut(id)
        && room.kind == AreaKind::Room
        && let Some(tile) = room.tiles.iter_mut().find(|t| t.content.has_battle())
    {
        mark_boss(tile);
        if tile.encounter.is_none() {
            tile.encounter = mash.resolve_boss_by_goals(&dungeon_id, difficulty, &goal_ids, loc);
        }
    }
    let in_tile_index = resolve_in_tile_index(&map, &in_area, raw_areatile);

    let mut snapshot = ExpeditionSnapshot {
        profile_label: make_profile_label(profile_dir),
        profile_dir: profile_dir.to_path_buf(),
        is_demo: false,
        dungeon_name: loc.dungeon_name(&dungeon_id),
        dungeon_id,
        difficulty,
        difficulty_name: loc.difficulty_name(difficulty),
        length,
        length_name: loc.length_name(length),
        quest_type_name: loc.quest_type_name(&quest_type),
        quest_type,
        goal_ids,
        in_area,
        in_tile_index,
        last_room_id,
        retreat_room,
        hunger_room_buffer,
        in_battle,
        entrance_id,
        party,
        supplies,
        extra_loot,
        map,
        stats: ExpeditionStats::default(),
        alerts: Vec::new(),
    };

    recompute_stats_and_alerts_with_loc(&mut snapshot, loc);
    Ok(snapshot)
}

fn load_tracker_hints(
    profile_dir: &Path,
    loc: &GameLocalization,
) -> HashMap<i32, Vec<(String, String)>> {
    let tracker_path = profile_dir.join("persist.curio_tracker.json");
    let mut hints: HashMap<i32, Vec<(String, String)>> = HashMap::new();
    let Ok(doc) = parse_file(&tracker_path) else {
        return hints;
    };
    let Some(results) = doc
        .get_path(&["base_root", "tracked_results"])
        .and_then(DsonValue::as_object)
    else {
        return hints;
    };

    for entry in results.values() {
        let Some(prop_h) = entry.get("prop_name_id").and_then(DsonValue::as_i32) else {
            continue;
        };
        let Some(item_h) = entry.get("item_id_hash").and_then(DsonValue::as_i32) else {
            continue;
        };
        let res = entry
            .get("curio_tracker_id")
            .and_then(DsonValue::as_str)
            .unwrap_or("")
            .to_string();
        let item_name = loc
            .supply_name_from_hash(item_h)
            .unwrap_or_else(|| format!("#{item_h}"));
        hints.entry(prop_h).or_default().push((item_name, res));
    }
    hints
}

fn resolve_curios(
    dyn_areas: &BTreeMap<String, DsonValue>,
    quest_type: &str,
    goal_ids: &[String],
    tracker_hints: &HashMap<i32, Vec<(String, String)>>,
    loc: &GameLocalization,
) -> (HashMap<i32, CurioInfo>, HashSet<i32>) {
    let mut resolved = HashMap::new();
    let mut quest_hashes = HashSet::new();

    // Include consumed copies so the three-of-a-kind quest heuristic still
    // identifies the remaining targets after the first interaction.
    let mut counts: HashMap<i32, usize> = HashMap::new();
    for da in dyn_areas.values() {
        if let Some(tiles) = da.get("tiles").and_then(DsonValue::as_object) {
            for dt in tiles.values() {
                if let Some(ch) = dt.get("curio_prop").and_then(DsonValue::as_i32)
                    && ch != 0
                {
                    *counts.entry(ch).or_insert(0) += 1;
                }
            }
        }
    }

    let is_quest_curio_mission = matches!(quest_type, "gather" | "activate");
    let goal_label = if goal_ids.is_empty() {
        quest_type.to_string()
    } else {
        goal_ids.join(", ")
    };

    for (&ch, &cnt) in &counts {
        let id = loc.curio_id_from_hash(ch);
        let info = if let Some(info) = id.and_then(|id| CurioInfo::from_catalog(id, ch, loc)) {
            info
        } else {
            // Unknown gather/activate targets appear three times without a tracker record.
            let hints = tracker_hints.get(&ch).filter(|rows| !rows.is_empty());
            let description = id.and_then(|id| loc.curio_description(id));
            let is_quest = description
                .as_deref()
                .is_some_and(|s| s.contains("任务目标"))
                || (is_quest_curio_mission && hints.is_none() && cnt == 3);
            let name = match id {
                Some(id) => loc.curio_name(id),
                None if is_quest => format!("任务奇物 ({goal_label})"),
                None => format!("未知奇物 ({ch})"),
            };

            let mut interactions = Vec::new();
            if is_quest {
                interactions.push(CurioInteraction {
                    supply_id: None,
                    supply_name: None,
                    outcomes: vec![CurioOutcomeEntry {
                        text: "100% 任务互动".into(),
                        tone: OutcomeTone::Neutral,
                    }],
                });
            }
            let note = if let Some(rows) = hints {
                let records: Vec<_> = rows
                    .iter()
                    .map(|(item, result)| {
                        if result.is_empty() {
                            item.clone()
                        } else {
                            format!("{item}→{result}")
                        }
                    })
                    .collect();
                Some(format!("存档记录：{}", records.join("、")))
            } else if is_quest {
                None
            } else {
                Some("未收录奇物，暂无交互记录。".into())
            };
            CurioInfo {
                id: id.map(str::to_owned),
                hash: ch,
                name,
                description,
                interactions,
                note,
                quest_supply: None,
                quest_supply_name: None,
                is_quest,
                risk: if is_quest {
                    CurioRisk::Quest
                } else {
                    CurioRisk::Caution
                },
            }
        };

        if info.is_quest {
            quest_hashes.insert(ch);
        }
        resolved.insert(ch, info);
    }

    (resolved, quest_hashes)
}

fn load_party_info(
    profile_dir: &Path,
    hero_ids: &[i32],
    loc: &GameLocalization,
) -> Vec<HeroInfo> {
    if hero_ids.is_empty() {
        return Vec::new();
    }
    let roster_path = profile_dir.join("persist.roster.json");
    let Ok(doc) = parse_file(&roster_path) else {
        return Vec::new();
    };
    let Some(heroes) = doc
        .get_path(&["base_root", "heroes"])
        .and_then(DsonValue::as_object)
    else {
        return Vec::new();
    };

    let mut party = Vec::with_capacity(hero_ids.len());
    for &hid in hero_ids {
        let Some(hero) = heroes.get(&hid.to_string()) else {
            continue;
        };
        let hd = hero
            .get_path(&["hero_file_data", "raw_data", "base_root"])
            .unwrap_or(hero);
        let actor = hd.get("actor");
        let class_id = hd
            .get("heroClass")
            .and_then(DsonValue::as_str)
            .unwrap_or("unknown")
            .to_string();
        let name = actor
            .and_then(|a| a.get("name"))
            .and_then(DsonValue::as_str)
            .map(str::to_string)
            .unwrap_or_else(|| format!("#{hid}"));
        let hp = actor
            .and_then(|a| a.get("current_hp"))
            .and_then(DsonValue::as_f32);
        let armour_rank = hd
            .get("armour_rank")
            .or_else(|| hd.get("armor_rank"))
            .and_then(DsonValue::as_i32)
            .unwrap_or(0)
            .clamp(0, 4) as usize;
        let max_hp = estimate_hero_max_hp(&class_id, armour_rank, hp);
        let colour_variation = actor
            .and_then(|a| a.get("colour_variation"))
            .and_then(DsonValue::as_i32)
            .map(|v| v.clamp(0, 3) as u8)
            .unwrap_or(0);
        let stress = hd.get("m_Stress").and_then(DsonValue::as_f32);

        party.push(HeroInfo {
            id: hid,
            name,
            class_zh: loc.hero_class_name(&class_id),
            class_id,
            colour_variation,
            hp,
            max_hp,
            stress,
        });
    }
    party
}

fn estimate_hero_max_hp(
    class_id: &str,
    armour_rank: usize,
    current_hp: Option<f32>,
) -> Option<f32> {
    let table: Option<[f32; 5]> = match class_id {
        "abomination" => Some([26.0, 31.0, 36.0, 41.0, 46.0]),
        "antiquarian" => Some([17.0, 20.0, 23.0, 26.0, 29.0]),
        "arbalest" | "musketeer" => Some([27.0, 32.0, 37.0, 42.0, 47.0]),
        "bounty_hunter" => Some([25.0, 30.0, 35.0, 40.0, 45.0]),
        "crusader" => Some([33.0, 40.0, 47.0, 54.0, 61.0]),
        "flagellant" => Some([22.0, 26.0, 30.0, 34.0, 38.0]),
        "grave_robber" => Some([20.0, 24.0, 28.0, 32.0, 36.0]),
        "hellion" => Some([26.0, 31.0, 36.0, 41.0, 46.0]),
        "highwayman" => Some([23.0, 28.0, 33.0, 38.0, 43.0]),
        "houndmaster" => Some([21.0, 25.0, 29.0, 33.0, 37.0]),
        "jester" => Some([19.0, 23.0, 27.0, 31.0, 35.0]),
        "leper" => Some([35.0, 42.0, 49.0, 56.0, 63.0]),
        "man_at_arms" => Some([31.0, 37.0, 43.0, 49.0, 55.0]),
        "occultist" => Some([19.0, 23.0, 27.0, 31.0, 35.0]),
        "plague_doctor" => Some([22.0, 26.0, 30.0, 34.0, 38.0]),
        "shieldbreaker" => Some([20.0, 24.0, 28.0, 32.0, 36.0]),
        "vestal" => Some([24.0, 29.0, 34.0, 39.0, 44.0]),
        _ => None,
    };
    let rank = armour_rank.min(4);
    match (table, current_hp) {
        (Some(t), Some(cur)) => Some(t[rank].max(cur.ceil())),
        (Some(t), None) => Some(t[rank]),
        (None, Some(cur)) => Some(cur.ceil().max(30.0)),
        (None, None) => None,
    }
}

fn extract_inventory(
    raid_root: Option<&DsonValue>,
    loc: &GameLocalization,
) -> (BTreeMap<String, SupplyStack>, Vec<LootItem>) {
    let mut supplies: BTreeMap<String, SupplyStack> = BTreeMap::new();
    let mut extra_loot: Vec<LootItem> = Vec::new();

    let Some(items) = raid_root
        .and_then(|r| r.get_path(&["party", "inventory", "items"]))
        .and_then(DsonValue::as_object)
    else {
        return (supplies, extra_loot);
    };

    for item in items.values() {
        let amount = item.get("amount").and_then(DsonValue::as_i32).unwrap_or(0);
        if amount <= 0 {
            continue;
        }
        let itype = item.get("type").and_then(DsonValue::as_str).unwrap_or("");
        let iid = item.get("id").and_then(DsonValue::as_str).unwrap_or("");

        match itype {
            "provision" => {
                let entry = supplies.entry("food".to_string()).or_insert(SupplyStack {
                    id: "food".to_string(),
                    name_zh: loc.supply_name("food"),
                    amount: 0,
                });
                entry.amount += amount;
            }
            "supply" => {
                let key = if iid.is_empty() { "supply" } else { iid }.to_string();
                let name_zh = if iid.is_empty() {
                    "补给".to_string()
                } else {
                    loc.supply_name(iid)
                };
                let entry = supplies.entry(key.clone()).or_insert(SupplyStack {
                    id: key,
                    name_zh,
                    amount: 0,
                });
                entry.amount += amount;
            }
            "estate" if matches!(iid, "the_blood" | "the_cure" | "snake_scale" | "aegis_scale") => {
                let key = iid.to_string();
                let entry = supplies.entry(key.clone()).or_insert(SupplyStack {
                    id: key,
                    name_zh: loc.supply_name(iid),
                    amount: 0,
                });
                entry.amount += amount;
            }
            "" => {}
            other => {
                extra_loot.push(LootItem {
                    name_zh: loc.loot_name(other, iid),
                    item_type: other.to_string(),
                    id: iid.to_string(),
                    amount,
                });
            }
        }
    }

    (supplies, extra_loot)
}

fn mark_boss(tile: &mut Tile) {
    tile.is_boss = true;
    // Keep combined content so the curio or treasure remains accessible.
    if tile.content == TileContent::Battle {
        tile.content = TileContent::BossBattle;
    }
}

#[allow(clippy::too_many_arguments)]
fn build_dungeon_map(
    sta_areas: &BTreeMap<String, DsonValue>,
    dyn_areas: &BTreeMap<String, DsonValue>,
    entrance_id: &str,
    curio_lookup: &HashMap<i32, CurioInfo>,
    dungeon_id: &str,
    difficulty: i32,
    goal_ids: &[String],
    loc: &GameLocalization,
    mash: &MashCatalog,
) -> Result<DungeonMap> {
    let mut xs = Vec::new();
    let mut ys = Vec::new();
    for sa in sta_areas.values() {
        if let Some(tiles) = sa.get("tiles").and_then(DsonValue::as_object) {
            for t in tiles.values() {
                if let Some(pos) = t.get("mappos").and_then(DsonValue::as_f32_slice)
                    && pos.len() >= 2
                {
                    xs.push(pos[0]);
                    ys.push(pos[1]);
                }
            }
        }
    }

    if xs.is_empty() || ys.is_empty() {
        return Err(PeekerError::InvalidSaveStructure("tile mappos coordinates"));
    }

    let min_x = xs.iter().copied().fold(f32::INFINITY, f32::min);
    let max_x = xs.iter().copied().fold(f32::NEG_INFINITY, f32::max);
    let min_y = ys.iter().copied().fold(f32::INFINITY, f32::min);
    let max_y = ys.iter().copied().fold(f32::NEG_INFINITY, f32::max);
    let bounds_w = (max_x - min_x).max(0.0);
    let bounds_h = (max_y - min_y).max(0.0);
    let width = bounds_w.round() as i32 + 1;
    let height = bounds_h.round() as i32 + 1;

    let mut areas = BTreeMap::new();
    let mut coord_index = BTreeMap::new();

    for (aid, sa) in sta_areas {
        let da = dyn_areas.get(aid);
        let kind = if sa.get("kind").and_then(DsonValue::as_i32).unwrap_or(0) == 0 {
            AreaKind::Room
        } else {
            AreaKind::Corridor
        };
        let knowledge = Knowledge::from_code(
            da.and_then(|d| d.get("knowledge"))
                .and_then(DsonValue::as_i32)
                .unwrap_or(0),
        );
        let reversed = da
            .and_then(|d| d.get("reversed"))
            .and_then(DsonValue::as_bool)
            .unwrap_or(false);

        let mut tile_entries: Vec<(usize, &String, &DsonValue)> = sa
            .get("tiles")
            .and_then(DsonValue::as_object)
            .map(|m| {
                m.iter()
                    .map(|(k, v)| {
                        let idx = k
                            .strip_prefix("tile")
                            .and_then(|n| n.parse::<usize>().ok())
                            .unwrap_or(0);
                        (idx, k, v)
                    })
                    .collect()
            })
            .unwrap_or_default();
        tile_entries.sort_by_key(|(idx, _, _)| *idx);

        let mut tiles = Vec::with_capacity(tile_entries.len());
        for (idx, tk, st_tile) in tile_entries {
            let Some(pos) = st_tile.get("mappos").and_then(DsonValue::as_f32_slice) else {
                continue;
            };
            if pos.len() < 2 {
                continue;
            }
            let mx = pos[0] - min_x;
            let my = pos[1] - min_y;
            let gx = mx.round() as i32;
            let gy = my.round() as i32;

            let dt_tile = da
                .and_then(|d| d.get("tiles"))
                .and_then(|t| t.get(tk));

            let content_code = dt_tile
                .and_then(|t| t.get("content"))
                .and_then(DsonValue::as_i32)
                .unwrap_or(0);
            let tile_knowledge = dt_tile
                .and_then(|t| t.get("knowledge"))
                .and_then(DsonValue::as_i32)
                .map(Knowledge::from_code)
                .unwrap_or(knowledge);
            let curio_hash = dt_tile
                .and_then(|t| t.get("curio_prop"))
                .and_then(DsonValue::as_i32)
                .unwrap_or(0);
            let mash_type = dt_tile
                .and_then(|t| t.get("mash_type"))
                .and_then(DsonValue::as_i32);
            let mash_index = dt_tile
                .and_then(|t| t.get("mash_index"))
                .and_then(DsonValue::as_i32);
            let mash_name = dt_tile
                .and_then(|t| t.get("mash_name"))
                .and_then(DsonValue::as_str);
            let door_to = st_tile
                .get_path(&["door_to", "area_to"])
                .and_then(DsonValue::as_str)
                .filter(|s| !s.is_empty() && *s != "none")
                .map(str::to_string);

            let content = TileContent::from_code(content_code);
            // curio_prop survives interaction. Only content tells us what's
            // still here, since walking past also marks the tile as visited.
            let curio = if content.can_have_curio() {
                curio_lookup.get(&curio_hash).cloned()
            } else {
                None
            };
            let encounter = mash.resolve_tile_encounter(
                dungeon_id,
                difficulty,
                kind,
                content,
                mash_type,
                mash_index,
                mash_name,
                goal_ids,
                loc,
            );

            coord_index.insert((gx, gy), (aid.clone(), tiles.len()));
            let mut tile = Tile {
                index: idx,
                key: tk.clone(),
                mx,
                my,
                gx,
                gy,
                knowledge: tile_knowledge,
                content,
                hunger_risk: None,
                is_boss: false,
                curio,
                encounter,
                door_to,
            };
            // Cleared battles can retain their mash type, index and name.
            if content.has_battle()
                && (content.is_boss()
                    || mash_type == Some(2)
                    || tile.encounter.as_ref().is_some_and(|e| {
                        e.mash_type == "boss"
                            || encounter_matches_kill_goal(&e.monster_ids, goal_ids)
                    })
                    || mash_name.is_some_and(|name| mash_name_matches_kill_goal(name, goal_ids)))
            {
                mark_boss(&mut tile);
            }
            tiles.push(tile);
        }

        let endpoints = if kind == AreaKind::Corridor && !tiles.is_empty() {
            let a = tiles
                .first()
                .and_then(|t| t.door_to.clone())
                .unwrap_or_else(|| "?".to_string());
            let b = tiles
                .last()
                .and_then(|t| t.door_to.clone())
                .unwrap_or_else(|| "?".to_string());
            Some((a, b))
        } else {
            None
        };

        areas.insert(
            aid.clone(),
            Area {
                id: aid.clone(),
                kind,
                knowledge,
                reversed,
                is_secret: aid.starts_with("sec"),
                is_entrance: aid == entrance_id,
                tiles,
                endpoints,
            },
        );
    }

    Ok(DungeonMap {
        width,
        height,
        bounds_w,
        bounds_h,
        min_x,
        min_y,
        areas,
        coord_index,
    })
}

/// Translate Darkest Dungeon's traversal-order `areatile` into the canonical tile index (`tile0..tileN-1`),
/// flipping the index when `static_dynamic.areas.<id>.reversed` is true.
fn resolve_in_tile_index(
    map: &DungeonMap,
    in_area: &str,
    raw_areatile: Option<usize>,
) -> Option<usize> {
    let Some(area) = map.areas.get(in_area) else {
        return raw_areatile;
    };
    if area.tiles.is_empty() {
        return raw_areatile;
    }
    if area.kind == AreaKind::Room {
        return raw_areatile.map(|_| area.tiles[0].index);
    }
    let step = raw_areatile?;
    let len = area.tiles.len();
    let clamped = step.min(len - 1);
    let vec_pos = if area.reversed {
        len - 1 - clamped
    } else {
        clamped
    };
    Some(area.tiles[vec_pos].index)
}

/// Recompute aggregated expedition statistics and actionable tactical warnings
/// using fallback localization.
pub fn recompute_stats_and_alerts(snap: &mut ExpeditionSnapshot) {
    let loc = GameLocalization::fallback_only();
    recompute_stats_and_alerts_with_loc(snap, &loc);
}

/// Recompute aggregated expedition statistics and actionable tactical warnings
/// using localized supply and curio terminology.
pub fn recompute_stats_and_alerts_with_loc(
    snap: &mut ExpeditionSnapshot,
    loc: &GameLocalization,
) {
    annotate_map_hunger_risk(snap);
    let mut stats = ExpeditionStats::default();
    let mut buffered_hunger = Vec::new();

    for area in snap.map.areas.values() {
        let ep = area
            .endpoints
            .as_ref()
            .map(|(a, b)| format!("{a}↔{b}"))
            .unwrap_or_default();
        for tile in &area.tiles {
            let Some(risk) = tile.hunger_risk else {
                continue;
            };
            let (list, status) = match risk.status {
                HungerRiskStatus::Active => (&mut stats.hunger_list, "可触发".to_string()),
                HungerRiskStatus::Buffered => (
                    &mut buffered_hunger,
                    format!("抵达时剩余缓冲 {} 个房间", risk.buffer_on_arrival),
                ),
            };
            list.push(ObjectiveRef {
                area_id: area.id.clone(),
                tile_key: Some(tile.key.clone()),
                category: ObjectiveCategory::Hunger,
                summary: format!("{} ({}) {} · {}", area.id, ep, tile.key, status),
            });
        }
        match area.kind {
            AreaKind::Room => {
                if !area.is_secret {
                    stats.total_rooms += 1;
                    if area.knowledge == Knowledge::Visited {
                        stats.visited_rooms += 1;
                    }
                }
                if let Some(tile) = area.tiles.first() {
                    if tile.content.has_battle() {
                        stats.room_battles += 1;
                        let lineup = tile
                            .encounter
                            .as_ref()
                            .map(|e| e.summary.as_str())
                            .unwrap_or_else(|| tile.content.label_zh());
                        stats.battles_list.push(ObjectiveRef {
                            area_id: area.id.clone(),
                            tile_key: Some(tile.key.clone()),
                            category: if tile.is_boss_battle() {
                                ObjectiveCategory::Boss
                            } else {
                                ObjectiveCategory::Battle
                            },
                            summary: format!("房间 {} · {}", area.id, lineup),
                        });
                    }
                    if tile.is_boss_battle() {
                        let boss_summary = tile
                            .encounter
                            .as_ref()
                            .map(|e| format!("Boss 房 {} · {}", area.id, e.summary))
                            .unwrap_or_else(|| format!("Boss 房 {}", area.id));
                        stats.quest_objectives.push(ObjectiveRef {
                            area_id: area.id.clone(),
                            tile_key: Some(tile.key.clone()),
                            category: ObjectiveCategory::Boss,
                            summary: boss_summary,
                        });
                    }
                    if let Some(curio) = &tile.curio {
                        stats.curios_total += 1;
                        if curio.is_quest {
                            stats.quest_objectives.push(ObjectiveRef {
                                area_id: area.id.clone(),
                                tile_key: Some(tile.key.clone()),
                                category: ObjectiveCategory::Quest,
                                summary: format!("房间 {} · {}", area.id, curio.name),
                            });
                        }
                        if curio.risk == CurioRisk::Danger {
                            stats.danger_curios.push(ObjectiveRef {
                                area_id: area.id.clone(),
                                tile_key: Some(tile.key.clone()),
                                category: ObjectiveCategory::DangerCurio,
                                summary: format!("房间 {} · {}", area.id, curio.name),
                            });
                        }
                    } else if tile.content.is_quest_content() {
                        stats.quest_objectives.push(ObjectiveRef {
                            area_id: area.id.clone(),
                            tile_key: Some(tile.key.clone()),
                            category: ObjectiveCategory::Quest,
                            summary: format!("任务房间 {}", area.id),
                        });
                    }
                    if area.is_secret {
                        let detail = tile
                            .curio
                            .as_ref()
                            .map(|c| c.name.clone())
                            .unwrap_or_else(|| tile.content.label_zh().to_string());
                        stats.secret_locations.push(ObjectiveRef {
                            area_id: area.id.clone(),
                            tile_key: Some(tile.key.clone()),
                            category: ObjectiveCategory::Secret,
                            summary: format!("隐藏房 {} · {}", area.id, detail),
                        });
                    }
                }
            }
            AreaKind::Corridor => {
                for tile in &area.tiles {
                    if tile.content.has_battle() {
                        stats.corridor_battles += 1;
                        let lineup = tile
                            .encounter
                            .as_ref()
                            .map(|e| e.summary.as_str())
                            .unwrap_or_else(|| tile.content.label_zh());
                        stats.battles_list.push(ObjectiveRef {
                            area_id: area.id.clone(),
                            tile_key: Some(tile.key.clone()),
                            category: if tile.is_boss_battle() {
                                ObjectiveCategory::Boss
                            } else {
                                ObjectiveCategory::Battle
                            },
                            summary: format!("{} ({}) {} · {}", area.id, ep, tile.key, lineup),
                        });
                    }
                    match tile.content {
                        TileContent::Trap => {
                            stats.traps += 1;
                            stats.traps_list.push(ObjectiveRef {
                                area_id: area.id.clone(),
                                tile_key: Some(tile.key.clone()),
                                category: ObjectiveCategory::Trap,
                                summary: format!("{} ({}) {}", area.id, ep, tile.key),
                            });
                        }
                        TileContent::Obstacle => {
                            stats.obstacles += 1;
                            stats.obstacles_list.push(ObjectiveRef {
                                area_id: area.id.clone(),
                                tile_key: Some(tile.key.clone()),
                                category: ObjectiveCategory::Obstacle,
                                summary: format!("{} ({}) {}", area.id, ep, tile.key),
                            });
                        }
                        TileContent::SecretEntrance => {
                            let target = tile.door_to.as_deref().unwrap_or("sec0");
                            stats.secret_locations.push(ObjectiveRef {
                                area_id: area.id.clone(),
                                tile_key: Some(tile.key.clone()),
                                category: ObjectiveCategory::Secret,
                                summary: format!(
                                    "隐藏入口 {} ({}) {} → {}",
                                    area.id, ep, tile.key, target
                                ),
                            });
                        }
                        _ => {}
                    }
                    if let Some(curio) = &tile.curio {
                        stats.curios_total += 1;
                        if curio.is_quest {
                            stats.quest_objectives.push(ObjectiveRef {
                                area_id: area.id.clone(),
                                tile_key: Some(tile.key.clone()),
                                category: ObjectiveCategory::Quest,
                                summary: format!("{} ({}) {} · {}", area.id, ep, tile.key, curio.name),
                            });
                        }
                        if curio.risk == CurioRisk::Danger {
                            stats.danger_curios.push(ObjectiveRef {
                                area_id: area.id.clone(),
                                tile_key: Some(tile.key.clone()),
                                category: ObjectiveCategory::DangerCurio,
                                summary: format!("{} ({}) {} · {}", area.id, ep, tile.key, curio.name),
                            });
                        }
                    }
                }
            }
        }
    }

    // Keep active checks first so a food alert always targets an active tile.
    stats.hunger_checks = stats.hunger_list.len();
    stats.buffered_hunger_checks = buffered_hunger.len();
    stats.hunger_list.extend(buffered_hunger);

    // Generate smart tactical alerts by cross-referencing map hazards against inventory!
    let mut alerts = Vec::new();
    let shovel_label = loc.supply_name("shovel");
    let key_label = loc.supply_name("skeleton_key");
    let food_label = loc.supply_name("food");

    let shovels = snap.supply_count("shovel");
    if stats.obstacles > 0 && (shovels as usize) < stats.obstacles {
        let first_obs = stats.obstacles_list.first();
        alerts.push(TacticalAlert {
            severity: AlertSeverity::Critical,
            message: format!(
                "{shovel_label}短缺！图上还有 {} 处障碍物，背包仅剩 {} 把{shovel_label}",
                stats.obstacles, shovels
            ),
            short_message: Some(format!(
                "{shovel_label}短缺 ({shovels}/{})",
                stats.obstacles
            )),
            target_area: first_obs.map(|o| o.area_id.clone()),
            target_tile_key: first_obs.and_then(|o| o.tile_key.clone()),
        });
    }

    let keys = snap.supply_count("skeleton_key");
    if !stats.secret_locations.is_empty() {
        let secret_ref = stats
            .secret_locations
            .iter()
            .find(|o| !o.area_id.starts_with("sec"))
            .or_else(|| stats.secret_locations.first());
        if keys <= 0 {
            alerts.push(TacticalAlert {
                severity: AlertSeverity::Warning,
                message: format!(
                    "本图存在隐藏房间，但背包缺少{key_label}（开箱将错失珍稀宝石）"
                ),
                short_message: Some(format!("有隐藏房 · 缺{key_label}")),
                target_area: secret_ref.map(|o| o.area_id.clone()),
                target_tile_key: secret_ref.and_then(|o| o.tile_key.clone()),
            });
        } else {
            alerts.push(TacticalAlert {
                severity: AlertSeverity::Info,
                message: format!(
                    "已定位隐藏房间，背包备有 {} 把{key_label}，请预留 1 把！",
                    keys
                ),
                short_message: Some(format!("隐藏房 ({key_label}×{keys})")),
                target_area: secret_ref.map(|o| o.area_id.clone()),
                target_tile_key: secret_ref.and_then(|o| o.tile_key.clone()),
            });
        }
    }

    let food = snap.supply_count("food");
    let needed_food = stats.hunger_checks * 4;
    if stats.hunger_checks > 0 && (food as usize) < needed_food {
        let first_hunger = stats.hunger_list.first();
        alerts.push(TacticalAlert {
            severity: AlertSeverity::Warning,
            message: format!(
                "{food_label}预警！图上有 {} 处可触发的饥饿检定（约需 {} 份{food_label}），当前剩余 {} 份",
                stats.hunger_checks, needed_food, food
            ),
            short_message: Some(format!(
                "{food_label}偏少 (剩{food}/需{needed_food})"
            )),
            target_area: first_hunger.map(|o| o.area_id.clone()),
            target_tile_key: first_hunger.and_then(|o| o.tile_key.clone()),
        });
    }

    if !stats.danger_curios.is_empty() {
        let example = loc.curio_name("shamblers_altar");
        let first_danger = stats.danger_curios.first();
        alerts.push(TacticalAlert {
            severity: AlertSeverity::Warning,
            message: format!(
                "发现 {} 处高危奇物（如{example}），互动前请核对！",
                stats.danger_curios.len()
            ),
            short_message: Some(format!(
                "高危奇物 ×{} ({example})",
                stats.danger_curios.len()
            )),
            target_area: first_danger.map(|o| o.area_id.clone()),
            target_tile_key: first_danger.and_then(|o| o.tile_key.clone()),
        });
    }

    snap.stats = stats;
    snap.alerts = alerts;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dson::DsonValue::{FloatArray, Int, Object, String as Str, StringArray};
    use crate::dson::dd_hash_i32;
    use crate::game::demo::build_demo_expedition;
    use crate::game::pathfinder::compute_route_from_tile;
    use crate::game::planner::{PlanMode, compute_auto_plan};

    fn object<const N: usize>(fields: [(&str, DsonValue); N]) -> DsonValue {
        Object(fields.into_iter().map(|(k, v)| (k.into(), v)).collect())
    }

    #[test]
    fn raid_party_hunger_fields_prefer_direct_buffer_and_preserve_negative_values() {
        let pos = object([("mappos", FloatArray(vec![0.0, 0.0]))]);
        let room = object([("tiles", object([("tile0", pos)]))]);
        let areas = object([("areas", object([("rm_a", room)]))]);
        let dynamic = object([
            ("static_save", object([("base_root", areas)])),
            ("areas", object([])),
        ]);
        let map = object([("static_dynamic", dynamic)]);
        let map_doc = object([("base_root", object([("map", map)]))]);
        let load = |party| {
            let raid_doc = object([("base_root", object([("party", party)]))]);
            load_expedition_from_docs(
                Path::new("test_profile"),
                &map_doc,
                Some(&raid_doc),
                &GameLocalization::fallback_only(),
                &MashCatalog::empty(),
            )
            .unwrap()
        };
        let inventory = object([("hunger_room_buffer", Int(2))]);
        for buffer in [2, 1, 0, -1] {
            let snap = load(object([
                ("retreat_room", Str("rm_a".into())),
                ("hunger_room_buffer", Int(buffer)),
                ("inventory", inventory.clone()),
            ]));
            assert_eq!(snap.retreat_room.as_deref(), Some("rm_a"));
            assert_eq!(snap.hunger_room_buffer, buffer);
        }
        let snap = load(object([
            ("retreat_room", Str("none".into())),
            ("inventory", inventory),
        ]));
        assert_eq!(snap.retreat_room, None);
        assert_eq!(snap.hunger_room_buffer, 2);
        let snap = load(object([("retreat_room", Str(String::new()))]));
        assert_eq!(snap.retreat_room, None);
        assert_eq!(snap.hunger_room_buffer, 0);
    }

    #[test]
    fn food_warning_counts_and_targets_only_active_checks() {
        let mut snap = build_demo_expedition();
        snap.supplies.get_mut("food").unwrap().amount = 0;
        snap.hunger_room_buffer = 1;
        recompute_stats_and_alerts(&mut snap);
        assert_eq!(snap.stats.hunger_checks, 1);
        assert_eq!(snap.stats.buffered_hunger_checks, 1);
        let list = &snap.stats.hunger_list;
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].area_id, "cr_i");
        assert!(list[0].summary.contains("可触发"));
        assert_eq!(list[1].area_id, "cr_d");
        assert!(list[1].summary.contains("1 个房间"));
        let alert = snap
            .alerts
            .iter()
            .find(|a| a.message.contains("饥饿"))
            .unwrap();
        assert_eq!(alert.target_area.as_deref(), Some("cr_i"));
        assert_eq!(alert.target_tile_key.as_deref(), Some("tile1"));
        assert!(alert.message.contains("1 处"));
        assert!(alert.message.contains("约需 4 份"));

        // One ration per hero covers the active check even with another tile listed.
        snap.supplies.get_mut("food").unwrap().amount = 4;
        recompute_stats_and_alerts(&mut snap);
        assert!(!snap.alerts.iter().any(|a| a.message.contains("饥饿")));

        snap.supplies.remove("food");
        snap.hunger_room_buffer = 2;
        recompute_stats_and_alerts(&mut snap);
        assert_eq!(snap.stats.hunger_checks, 0);
        assert_eq!(snap.stats.buffered_hunger_checks, 2);
        assert_eq!(snap.stats.hunger_list.len(), 2);
        for (id, rooms) in [("cr_d", 2), ("cr_i", 1)] {
            let item = snap
                .stats
                .hunger_list
                .iter()
                .find(|o| o.area_id == id)
                .unwrap();
            assert!(item.summary.contains(&format!("缓冲 {rooms} 个房间")));
        }
        assert!(!snap.alerts.iter().any(|a| a.message.contains("饥饿")));
    }

    // Each room supplies its id, content, mash_type and mash_name as saved in the map.
    fn load_rooms(
        rooms: &[(&str, i32, i32, &str)],
        final_room_id: &str,
        quest_type: &str,
        goals: &[&str],
        mash: &MashCatalog,
    ) -> ExpeditionSnapshot {
        let mut positions = BTreeMap::new();
        let mut events = BTreeMap::new();
        for (i, &(id, content, mash_type, name)) in rooms.iter().enumerate() {
            let pos = object([("mappos", FloatArray(vec![i as f32, 0.0]))]);
            let tile = object([
                ("content", Int(content)),
                ("mash_type", Int(mash_type)),
                ("mash_index", Int(0)),
                ("mash_name", Str(name.into())),
                ("curio_prop", Int(dd_hash_i32("ancestors_knapsack"))),
            ]);
            positions.insert(
                id.into(),
                object([("kind", Int(0)), ("tiles", object([("tile0", pos)]))]),
            );
            events.insert(id.into(), object([("tiles", object([("tile0", tile)]))]));
        }
        let static_save = object([("base_root", object([("areas", Object(positions))]))]);
        let dynamic = object([("static_save", static_save), ("areas", Object(events))]);
        let map = object([
            ("static_dynamic", dynamic),
            ("final_room_id", Str(final_room_id.into())),
        ]);
        let raid = object([
            ("dungeon", Str("weald".into())),
            ("difficulty", Int(1)),
            ("type", Str(quest_type.into())),
            (
                "goal_ids",
                StringArray(goals.iter().map(|s| s.to_string()).collect()),
            ),
        ]);
        let map_doc = object([("base_root", object([("map", map)]))]);
        let raid_doc = object([("base_root", object([("raid_instance", raid)]))]);
        load_expedition_from_docs(
            Path::new("test_profile"),
            &map_doc,
            Some(&raid_doc),
            &GameLocalization::fallback_only(),
            mash,
        )
        .unwrap()
    }

    #[test]
    fn hag_battle_is_a_boss_objective_with_or_without_game_data() {
        let mut catalog = MashCatalog::empty();
        catalog.load_table_str("weald", 1, "boss: .types cauldron_empty_A hag_A");
        for mash in [&MashCatalog::empty(), &catalog] {
            let snap = load_rooms(
                &[("rooB", 1, 2, "")],
                "none",
                "kill_boss",
                &["kill_hag_A"],
                mash,
            );
            let room = &snap.map.areas["rooB"];
            let tile = &room.tiles[0];
            assert!(room.has_boss() && tile.is_boss);
            assert_eq!(tile.content, TileContent::BossBattle);
            assert_eq!(tile.encounter.is_some(), mash.is_loaded());
            if let Some(encounter) = &tile.encounter {
                assert_eq!(encounter.monster_ids, ["cauldron_empty_A", "hag_A"]);
            }
            for list in [&snap.stats.quest_objectives, &snap.stats.battles_list] {
                assert_eq!(list.len(), 1);
                assert_eq!(list[0].area_id, "rooB");
                assert_eq!(list[0].category, ObjectiveCategory::Boss);
            }
        }
    }

    #[test]
    fn cleared_final_room_ignores_stale_boss_data() {
        let mut mash = MashCatalog::empty();
        mash.load_table_str("weald", 1, "boss: .types hag_A");
        let snap = load_rooms(
            &[("rooB", 0, 2, "")],
            "rooB",
            "kill_boss",
            &["kill_hag_A"],
            &mash,
        );
        let room = &snap.map.areas["rooB"];
        assert!(!room.has_boss() && !room.tiles[0].is_boss);
        assert!(room.tiles[0].encounter.is_none());
        assert!(snap.stats.quest_objectives.is_empty());
        assert!(snap.stats.battles_list.is_empty());
    }

    #[test]
    fn boss_battles_keep_curios_and_treasure() {
        for code in [6, 10] {
            let snap = load_rooms(
                &[("rooB", code, 2, "")],
                "",
                "kill_boss",
                &["kill_countess_D"],
                &MashCatalog::empty(),
            );
            let tile = &snap.map.areas["rooB"].tiles[0];
            assert!(tile.is_boss && tile.is_boss_battle());
            assert_eq!(tile.content, TileContent::from_code(code));
            assert_eq!(
                tile.curio.as_ref().unwrap().hash,
                dd_hash_i32("ancestors_knapsack")
            );
            assert_eq!(snap.stats.curios_total, 1);
            assert_eq!(
                snap.stats.quest_objectives[0].category,
                ObjectiveCategory::Boss
            );
            assert_eq!(snap.stats.battles_list[0].category, ObjectiveCategory::Boss);
        }
    }

    #[test]
    fn named_battles_match_raw_name_or_resolved_monsters_only_for_the_target() {
        let crow = load_rooms(
            &[("rooB", 1, 3, "crow_1")],
            "",
            "kill_boss",
            &["kill_crow_A"],
            &MashCatalog::empty(),
        );
        assert!(crow.map.areas["rooB"].has_boss());

        let mut mash = MashCatalog::empty();
        mash.load_table_str(
            "weald",
            1,
            "named: .name named_croc_boss_3 .types croc_B\nnamed: .name other .types baron_B",
        );
        let courtyard = load_rooms(
            &[("rooB", 1, 3, "named_croc_boss_3"), ("rooC", 1, 3, "other")],
            "",
            "kill_boss",
            &["kill_baron_B"],
            &mash,
        );
        assert!(!courtyard.map.areas["rooB"].has_boss());
        assert!(courtyard.map.areas["rooC"].has_boss());
        assert_eq!(courtyard.stats.quest_objectives.len(), 1);
    }

    #[test]
    fn final_room_requires_a_kill_quest_and_no_other_boss() {
        let mut mash = MashCatalog::empty();
        mash.load_table_str("weald", 1, "boss: .types hag_A");
        let rooms = [("rooB", 1, 1, "")];
        let by_type = load_rooms(&rooms, "rooB", "kill_statue", &[], &mash);
        assert!(by_type.map.areas["rooB"].has_boss());
        let by_goal = load_rooms(&rooms, "rooB", "plot_quest", &["kill_hag_A"], &mash);
        let tile = &by_goal.map.areas["rooB"].tiles[0];
        assert!(tile.is_boss);
        assert_eq!(tile.content, TileContent::BossBattle);
        assert_eq!(tile.encounter.as_ref().unwrap().monster_ids, ["hag_A"]);

        let explore = load_rooms(&rooms, "rooB", "explore", &[], &mash);
        assert!(!explore.map.areas["rooB"].has_boss());
        let other_boss = load_rooms(
            &[("rooB", 1, 1, ""), ("rooC", 6, 2, "")],
            "rooB",
            "kill_boss",
            &["kill_hag_A"],
            &mash,
        );
        assert!(!other_boss.map.areas["rooB"].has_boss());
        assert!(other_boss.map.areas["rooC"].has_boss());
    }

    #[test]
    fn uncatalogued_curios_preserve_tracker_results_and_xml_quest_markers() {
        let mut loc = GameLocalization::fallback_only();
        loc.load_xml_str(
            r#"<root><language id="schinese">
                <entry id="str_curio_title_custom_quest"><![CDATA[石像]]></entry>
                <entry id="str_curio_content_custom_quest"><![CDATA[石像（任务目标）]]></entry>
            </language></root>"#,
        );
        let quest = dd_hash_i32("custom_quest");
        let tracked = dd_hash_i32("custom_chest");
        let unknown = dd_hash_i32("custom_fountain");
        let tiles = [quest, tracked, unknown]
            .into_iter()
            .enumerate()
            .map(|(i, hash)| {
                let tile = Object(BTreeMap::from([("curio_prop".into(), Int(hash))]));
                (format!("tile{i}"), tile)
            })
            .collect();
        let room = Object(BTreeMap::from([("tiles".into(), Object(tiles))]));
        let areas = BTreeMap::from([("room".into(), room)]);
        let hints = HashMap::from([(
            tracked,
            vec![
                ("铁铲".into(), "loot".into()),
                ("火把".into(), String::new()),
            ],
        )]);
        let (lookup, quests) = resolve_curios(&areas, "explore", &[], &hints, &loc);
        assert_eq!(quests, HashSet::from([quest]));
        assert_eq!(lookup[&quest].name, "石像");
        assert_eq!(lookup[&quest].risk, CurioRisk::Quest);
        let row = &lookup[&quest].interactions[0];
        assert!(row.supply_id.is_none() && row.supply_name.is_none());
        assert_eq!(row.outcomes[0].text, "100% 任务互动");
        assert_eq!(row.outcomes[0].tone, OutcomeTone::Neutral);
        assert!(lookup[&tracked].interactions.is_empty());
        assert_eq!(
            lookup[&tracked].note.as_deref(),
            Some("存档记录：铁铲→loot、火把")
        );
        assert!(lookup[&unknown].interactions.is_empty());
        assert_eq!(
            lookup[&unknown].note.as_deref(),
            Some("未收录奇物，暂无交互记录。")
        );
    }

    #[test]
    fn plans_skip_consumed_curios_but_keep_passed_ones() {
        let loc = GameLocalization::fallback_only();
        let quest = dd_hash_i32("test_unknown_quest_item");
        let loot = dd_hash_i32("ancestors_knapsack");
        // All tiles were walked over. Only tiles 0 and 1 were interacted with.
        let mut positions = BTreeMap::new();
        let mut events = BTreeMap::new();
        for (i, (content, hash)) in [(0, loot), (0, quest), (7, quest), (7, loot), (7, quest)]
            .into_iter()
            .enumerate()
        {
            let key = format!("tile{i}");
            let pos = FloatArray(vec![i as f32, 0.0]);
            positions.insert(
                key.clone(),
                Object(BTreeMap::from([("mappos".into(), pos)])),
            );
            events.insert(
                key,
                Object(BTreeMap::from([
                    ("knowledge".into(), Int(3)),
                    ("content".into(), Int(content)),
                    ("curio_prop".into(), Int(hash)),
                ])),
            );
        }
        let corridor = |tiles| {
            let area = Object(BTreeMap::from([
                ("kind".into(), Int(1)),
                ("tiles".into(), Object(tiles)),
            ]));
            BTreeMap::from([("coAB".into(), area)])
        };
        let dynamic = corridor(events);
        let (lookup, _) = resolve_curios(&dynamic, "gather", &[], &HashMap::new(), &loc);
        let mut snap = build_demo_expedition();
        snap.in_area = "coAB".into();
        snap.in_tile_index = Some(0);
        snap.map = build_dungeon_map(
            &corridor(positions),
            &dynamic,
            "rooA",
            &lookup,
            "crypts",
            1,
            &[],
            &loc,
            &MashCatalog::empty(),
        )
        .unwrap();
        recompute_stats_and_alerts(&mut snap);
        assert_eq!(snap.stats.curios_total, 3);
        assert_eq!(snap.stats.quest_objectives.len(), 2);
        let route = compute_route_from_tile(&snap.map, "coAB", Some(0), "coAB", Some(4)).unwrap();
        assert_eq!(route.curios, 3);
        for mode in [
            PlanMode::FastestQuest,
            PlanMode::SafeMaxProfit,
            PlanMode::BountyRaid,
        ] {
            let plan = compute_auto_plan(&snap, mode).unwrap();
            assert!(plan.steps.iter().any(|step| step.tile_index == 1));
            let stops: Vec<_> = plan.waypoints.iter().map(|wp| wp.tile_index).collect();
            assert_eq!(stops, [2, 3, 4], "{mode:?}");
        }
    }

    #[test]
    fn resolve_in_tile_index_flips_reversed_corridor_and_preserves_forward() {
        let mut snap = build_demo_expedition();
        // cr_e has 6 tiles: tile0..tile5
        assert_eq!(
            resolve_in_tile_index(&snap.map, "cr_e", Some(0)),
            Some(0)
        );
        assert_eq!(
            resolve_in_tile_index(&snap.map, "cr_e", Some(2)),
            Some(2)
        );

        // Mark cr_e as reversed (entered from rm_f at tile5):
        // areatile = 0 -> tile5; areatile = 1 -> tile4; areatile = 5 -> tile0
        snap.map.areas.get_mut("cr_e").unwrap().reversed = true;
        assert_eq!(
            resolve_in_tile_index(&snap.map, "cr_e", Some(0)),
            Some(5)
        );
        assert_eq!(
            resolve_in_tile_index(&snap.map, "cr_e", Some(1)),
            Some(4)
        );
        assert_eq!(
            resolve_in_tile_index(&snap.map, "cr_e", Some(5)),
            Some(0)
        );
        // Out-of-range areatile clamps safely without underflow
        assert_eq!(
            resolve_in_tile_index(&snap.map, "cr_e", Some(99)),
            Some(0)
        );
        // Room always maps to tile0
        assert_eq!(
            resolve_in_tile_index(&snap.map, "rm_b", Some(0)),
            Some(0)
        );
    }
}
