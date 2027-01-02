use std::collections::{BTreeMap, HashMap};
use std::path::Path;

use crate::data::GameData;
use crate::data::curios::{CurioRisk, OutcomeTone};
use crate::data::encounters::{
    EncounterDb, EncounterKind, encounter_matches_kill_goal, mash_name_matches_kill_goal,
};
use crate::data::heroes::estimate_max_hp;
use crate::data::locale::Locale;
use crate::dson::{DsonValue, dd_hash_u32, parse_file};
use crate::error::{Error, Result};

use super::analyze::analyze_expedition;
use super::{
    Area, AreaKind, Curio, CurioInteraction, CurioOutcome, DungeonMap, Expedition, Hero, ItemStack,
    Knowledge, LabeledId, LabeledLevel, LootStack, Quest, RoomProgress, Tile, TileContent, TilePos,
};

/// Strictly read-only save decoder that parses Darkest Dungeon's binary DSON save files
/// in `profile_dir` into a normalized [`Expedition`].
pub fn decode_expedition(profile_dir: &Path, game: &GameData) -> Result<Expedition> {
    let map_path = profile_dir.join("persist.map.json");
    if !map_path.is_file() {
        return Err(Error::NotInExpedition(profile_dir.to_path_buf()));
    }
    let raid_path = profile_dir.join("persist.raid.json");

    let map_doc = parse_file(&map_path)?;
    let raid_doc = raid_path.is_file().then(|| parse_file(&raid_path).ok()).flatten();
    decode_from_docs(
        profile_dir,
        &map_doc,
        raid_doc.as_ref(),
        &game.locale,
        &game.encounters,
    )
}

fn decode_from_docs(
    profile_dir: &Path,
    map_doc: &DsonValue,
    raid_doc: Option<&DsonValue>,
    loc: &Locale,
    encounters: &EncounterDb,
) -> Result<Expedition> {
    let mp = map_doc
        .path(&["base_root", "map"])
        .ok_or(Error::InvalidSave("base_root.map"))?;
    let dyn_areas = mp
        .path(&["static_dynamic", "areas"])
        .and_then(DsonValue::as_object)
        .ok_or(Error::InvalidSave("map.static_dynamic.areas"))?;

    let static_save_val = mp
        .path(&["static_dynamic", "static_save"])
        .ok_or(Error::InvalidSave("map.static_dynamic.static_save"))?;
    let static_save_nested = static_save_val.nested_dson()?;
    let sta_root = static_save_nested.as_ref().unwrap_or(static_save_val);
    let sta_areas = sta_root
        .path(&["base_root", "areas"])
        .and_then(DsonValue::as_object)
        .ok_or(Error::InvalidSave("static_save.base_root.areas"))?;

    let raid_root = raid_doc.and_then(|d| d.get("base_root"));
    let ri = raid_root.and_then(|r| r.get("raid_instance"));

    let dungeon_id = ri
        .and_then(|v| v.get("dungeon"))
        .and_then(DsonValue::str)
        .unwrap_or("unknown")
        .to_string();
    let quest_kind = ri
        .and_then(|v| v.get("type"))
        .and_then(DsonValue::str)
        .unwrap_or("unknown")
        .to_string();
    let difficulty = ri
        .and_then(|v| v.get("difficulty"))
        .and_then(DsonValue::i32)
        .unwrap_or(0);
    let length = ri
        .and_then(|v| v.get("length"))
        .and_then(DsonValue::i32)
        .unwrap_or(0);
    let goals = ri
        .and_then(|v| v.get("goal_ids"))
        .map(DsonValue::str_vec)
        .unwrap_or_default();

    let entrance = mp
        .get("entrance_id")
        .and_then(DsonValue::ascii4)
        .unwrap_or_else(|| "rm_a".to_string());
    let final_room_id = mp
        .get("final_room_id")
        .and_then(DsonValue::ascii4)
        .filter(|id| !matches!(id.trim(), "" | "none" | "0x00000000"));
    let in_area = raid_root
        .and_then(|r| r.get("in_area"))
        .and_then(DsonValue::ascii4)
        .unwrap_or_else(|| entrance.clone());
    let raw_areatile = raid_root
        .and_then(|r| r.get("areatile"))
        .and_then(DsonValue::i32)
        .and_then(|v| usize::try_from(v).ok());
    let last_room = raid_root
        .and_then(|r| r.get("last_room_id"))
        .and_then(DsonValue::ascii4)
        .filter(|s| !s.is_empty() && s != "none");
    let retreat_room = raid_root
        .and_then(|r| r.path(&["party", "retreat_room"]))
        .and_then(DsonValue::ascii4)
        .filter(|s| !s.is_empty() && s != "none");
    let hunger_buffer = raid_root
        .and_then(|r| r.path(&["party", "hunger_room_buffer"]))
        .and_then(DsonValue::i32)
        .or_else(|| {
            raid_root
                .and_then(|r| r.path(&["party", "inventory", "hunger_room_buffer"]))
                .and_then(DsonValue::i32)
        })
        .unwrap_or(0);
    let in_battle = raid_root
        .and_then(|r| r.get("inbattle"))
        .and_then(DsonValue::bool)
        .unwrap_or(false);

    let tracker_hints = load_tracker_hints(profile_dir, loc);
    let curio_lookup = resolve_curios(dyn_areas, &quest_kind, &goals, &tracker_hints, loc);

    let party_ids = raid_root
        .and_then(|r| r.path(&["party", "heroes"]))
        .and_then(DsonValue::i32_vec)
        .unwrap_or_default();
    let party = load_party_info(profile_dir, &party_ids, loc);
    let (supplies, loot) = extract_inventory(raid_root, loc);

    let mut map = build_dungeon_map(
        sta_areas,
        dyn_areas,
        &entrance,
        &curio_lookup,
        &dungeon_id,
        difficulty,
        &goals,
        loc,
        encounters,
    )?;

    let kill_quest =
        quest_kind.starts_with("kill_") || goals.iter().any(|g| g.starts_with("kill_"));
    if kill_quest
        && let Some(id) = final_room_id.as_deref()
        && !map.areas.values().any(Area::has_boss)
        && let Some(room) = map.areas.get_mut(id)
        && room.kind == AreaKind::Room
        && let Some(tile) = room.tiles.iter_mut().find(|t| t.content.has_battle())
    {
        mark_boss(tile);
        if tile.encounter.is_none() {
            tile.encounter =
                encounters.resolve_boss_by_goals(&dungeon_id, difficulty, &goals, loc);
        }
    }

    let party_pos = resolve_party_pos(&map, &in_area, raw_areatile, &entrance);
    let key = compute_expedition_key(profile_dir, &dungeon_id, &entrance, &map);

    let mut expedition = Expedition {
        key,
        is_demo: false,
        dungeon: LabeledId {
            name: loc.dungeon_name(&dungeon_id),
            id: dungeon_id,
        },
        quest: Quest {
            name: loc.quest_type_name(&quest_kind),
            kind: quest_kind,
            goals,
        },
        difficulty: LabeledLevel {
            level: difficulty,
            name: loc.difficulty_name(difficulty),
        },
        length: LabeledLevel {
            level: length,
            name: loc.length_name(length),
        },
        entrance,
        party_pos,
        retreat_room,
        last_room,
        hunger_buffer,
        in_battle,
        party,
        supplies,
        loot,
        map,
        progress: RoomProgress::default(),
        alerts: Vec::new(),
    };

    analyze_expedition(&mut expedition, loc);
    Ok(expedition)
}

fn compute_expedition_key(
    profile_dir: &Path,
    dungeon_id: &str,
    entrance: &str,
    map: &DungeonMap,
) -> String {
    let mut sig = format!("{}|{dungeon_id}|{entrance}|{}", profile_dir.display(), map.areas.len());
    for (id, area) in &map.areas {
        if let Some(t) = area.tiles.first() {
            sig.push_str(&format!("|{id}:{:.1},{:.1}", t.x, t.y));
        }
    }
    format!("exp-{:08x}", dd_hash_u32(&sig))
}

fn load_tracker_hints(profile_dir: &Path, loc: &Locale) -> HashMap<i32, Vec<(String, String)>> {
    let tracker_path = profile_dir.join("persist.curio_tracker.json");
    let mut hints: HashMap<i32, Vec<(String, String)>> = HashMap::new();
    let Ok(doc) = parse_file(&tracker_path) else {
        return hints;
    };
    let Some(results) = doc
        .path(&["base_root", "tracked_results"])
        .and_then(DsonValue::as_object)
    else {
        return hints;
    };

    for entry in results.values() {
        let Some(prop_h) = entry.get("prop_name_id").and_then(DsonValue::i32) else {
            continue;
        };
        let Some(item_h) = entry.get("item_id_hash").and_then(DsonValue::i32) else {
            continue;
        };
        let res = entry
            .get("curio_tracker_id")
            .and_then(DsonValue::str)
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
    quest_kind: &str,
    goals: &[String],
    tracker_hints: &HashMap<i32, Vec<(String, String)>>,
    loc: &Locale,
) -> HashMap<i32, Curio> {
    let mut resolved = HashMap::new();
    let mut counts: HashMap<i32, usize> = HashMap::new();

    for da in dyn_areas.values() {
        if let Some(tiles) = da.get("tiles").and_then(DsonValue::as_object) {
            for dt in tiles.values() {
                if let Some(ch) = dt.get("curio_prop").and_then(DsonValue::i32)
                    && ch != 0
                {
                    *counts.entry(ch).or_insert(0) += 1;
                }
            }
        }
    }

    let is_quest_curio_mission = matches!(quest_kind, "gather" | "activate");
    let goal_label = if goals.is_empty() {
        quest_kind.to_string()
    } else {
        goals.join(", ")
    };

    for (&ch, &cnt) in &counts {
        let id = loc.curio_id_from_hash(ch);
        let info = if let Some(info) = id.and_then(|id| Curio::from_catalog(id, ch, loc)) {
            info
        } else {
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
                    outcomes: vec![CurioOutcome {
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

            Curio {
                id: id.map(str::to_owned),
                hash: ch,
                name,
                description,
                interactions,
                note,
                quest_supply: None,
                is_quest,
                is_treasure: false,
                risk: if is_quest {
                    CurioRisk::Quest
                } else {
                    CurioRisk::Caution
                },
            }
        };
        resolved.insert(ch, info);
    }

    resolved
}

fn load_party_info(profile_dir: &Path, hero_ids: &[i32], loc: &Locale) -> Vec<Hero> {
    if hero_ids.is_empty() {
        return Vec::new();
    }
    let roster_path = profile_dir.join("persist.roster.json");
    let Ok(doc) = parse_file(&roster_path) else {
        return Vec::new();
    };
    let Some(heroes) = doc
        .path(&["base_root", "heroes"])
        .and_then(DsonValue::as_object)
    else {
        return Vec::new();
    };

    let mut party = Vec::with_capacity(hero_ids.len());
    for &hid in hero_ids {
        let Some(hero) = heroes.get(&hid.to_string()) else {
            continue;
        };
        let nested_raw = hero
            .path(&["hero_file_data", "raw_data"])
            .and_then(|v| v.nested_dson().ok().flatten());
        let hd = nested_raw
            .as_ref()
            .and_then(|d| d.get("base_root"))
            .or_else(|| hero.path(&["hero_file_data", "raw_data", "base_root"]))
            .unwrap_or(hero);

        let actor = hd.get("actor");
        let class_id = hd
            .get("heroClass")
            .and_then(DsonValue::str)
            .unwrap_or("unknown")
            .to_string();
        let name = actor
            .and_then(|a| a.get("name"))
            .and_then(DsonValue::str)
            .map(str::to_string)
            .unwrap_or_else(|| format!("#{hid}"));
        let hp = actor
            .and_then(|a| a.get("current_hp"))
            .and_then(DsonValue::f32);
        let armour_rank = hd
            .get("armour_rank")
            .or_else(|| hd.get("armor_rank"))
            .and_then(DsonValue::i32)
            .unwrap_or(0)
            .clamp(0, 4) as usize;
        let max_hp = estimate_max_hp(&class_id, armour_rank, hp);
        let skin = actor
            .and_then(|a| a.get("colour_variation"))
            .and_then(DsonValue::i32)
            .map(|v| v.clamp(0, 3) as u8)
            .unwrap_or(0);
        let stress = hd.get("m_Stress").and_then(DsonValue::f32);

        party.push(Hero {
            id: hid,
            name,
            class_name: loc.hero_class_name(&class_id),
            class_id,
            skin,
            hp,
            max_hp,
            stress,
        });
    }
    party
}

fn extract_inventory(
    raid_root: Option<&DsonValue>,
    loc: &Locale,
) -> (BTreeMap<String, ItemStack>, Vec<LootStack>) {
    let mut supplies: BTreeMap<String, ItemStack> = BTreeMap::new();
    let mut loot: Vec<LootStack> = Vec::new();

    let Some(items) = raid_root
        .and_then(|r| r.path(&["party", "inventory", "items"]))
        .and_then(DsonValue::as_object)
    else {
        return (supplies, loot);
    };

    for item in items.values() {
        let amount = item.get("amount").and_then(DsonValue::i32).unwrap_or(0);
        if amount <= 0 {
            continue;
        }
        let itype = item.get("type").and_then(DsonValue::str).unwrap_or("");
        let iid = item.get("id").and_then(DsonValue::str).unwrap_or("");

        match itype {
            "provision" => {
                let entry = supplies.entry("food".to_string()).or_insert_with(|| ItemStack {
                    id: "food".to_string(),
                    name: loc.supply_name("food"),
                    amount: 0,
                });
                entry.amount += amount;
            }
            "supply" => {
                let key = if iid.is_empty() { "supply" } else { iid }.to_string();
                let name = if iid.is_empty() {
                    "补给".to_string()
                } else {
                    loc.supply_name(iid)
                };
                let entry = supplies.entry(key.clone()).or_insert(ItemStack {
                    id: key,
                    name,
                    amount: 0,
                });
                entry.amount += amount;
            }
            "estate" if matches!(iid, "the_blood" | "the_cure" | "snake_scale" | "aegis_scale") => {
                let key = iid.to_string();
                let entry = supplies.entry(key.clone()).or_insert_with(|| ItemStack {
                    id: key,
                    name: loc.supply_name(iid),
                    amount: 0,
                });
                entry.amount += amount;
            }
            "" => {}
            other => {
                loot.push(LootStack {
                    name: loc.loot_name(other, iid),
                    kind: other.to_string(),
                    id: iid.to_string(),
                    amount,
                });
            }
        }
    }

    (supplies, loot)
}

fn mark_boss(tile: &mut Tile) {
    tile.is_boss = true;
    if tile.content == TileContent::Battle {
        tile.content = TileContent::BossBattle;
    }
}

#[allow(clippy::too_many_arguments)]
fn build_dungeon_map(
    sta_areas: &BTreeMap<String, DsonValue>,
    dyn_areas: &BTreeMap<String, DsonValue>,
    entrance_id: &str,
    curio_lookup: &HashMap<i32, Curio>,
    dungeon_id: &str,
    difficulty: i32,
    goals: &[String],
    loc: &Locale,
    encounters: &EncounterDb,
) -> Result<DungeonMap> {
    let mut min_x = f32::INFINITY;
    let mut min_y = f32::INFINITY;
    let mut found_pos = false;

    for sa in sta_areas.values() {
        if let Some(tiles) = sa.get("tiles").and_then(DsonValue::as_object) {
            for t in tiles.values() {
                if let Some(pos) = t.get("mappos").and_then(DsonValue::f32_vec)
                    && pos.len() >= 2
                {
                    min_x = min_x.min(pos[0]);
                    min_y = min_y.min(pos[1]);
                    found_pos = true;
                }
            }
        }
    }

    if !found_pos {
        return Err(Error::InvalidSave("tile mappos coordinates"));
    }

    let mut areas = BTreeMap::new();

    for (aid, sa) in sta_areas {
        let da = dyn_areas.get(aid);
        let kind = if sa.get("kind").and_then(DsonValue::i32).unwrap_or(0) == 0 {
            AreaKind::Room
        } else {
            AreaKind::Corridor
        };
        let knowledge = Knowledge::from_code(
            da.and_then(|d| d.get("knowledge"))
                .and_then(DsonValue::i32)
                .unwrap_or(0),
        );
        let reversed = da
            .and_then(|d| d.get("reversed"))
            .and_then(DsonValue::bool)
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
        for (_, tk, st_tile) in tile_entries {
            let Some(pos) = st_tile.get("mappos").and_then(DsonValue::f32_vec) else {
                continue;
            };
            if pos.len() < 2 {
                continue;
            }
            let x = ((pos[0] - min_x) * 1000.0).round() / 1000.0;
            let y = ((pos[1] - min_y) * 1000.0).round() / 1000.0;

            let dt_tile = da.and_then(|d| d.get("tiles")).and_then(|t| t.get(tk));

            let content_code = dt_tile
                .and_then(|t| t.get("content"))
                .and_then(DsonValue::i32)
                .unwrap_or(0);
            let tile_knowledge = dt_tile
                .and_then(|t| t.get("knowledge"))
                .and_then(DsonValue::i32)
                .map(Knowledge::from_code)
                .unwrap_or(knowledge);
            let curio_hash = dt_tile
                .and_then(|t| t.get("curio_prop"))
                .and_then(DsonValue::i32)
                .unwrap_or(0);
            let mash_type = dt_tile.and_then(|t| t.get("mash_type")).and_then(DsonValue::i32);
            let mash_index = dt_tile
                .and_then(|t| t.get("mash_index"))
                .and_then(DsonValue::i32);
            let mash_name = dt_tile.and_then(|t| t.get("mash_name")).and_then(DsonValue::str);
            let door_to = st_tile
                .path(&["door_to", "area_to"])
                .and_then(DsonValue::ascii4)
                .filter(|s| !s.is_empty() && s != "none" && s != "0x00000000");

            let content = TileContent::from_code(content_code);
            let curio = if content.can_have_curio() {
                curio_lookup.get(&curio_hash).cloned()
            } else {
                None
            };
            let encounter = encounters.resolve_tile_encounter(
                dungeon_id,
                difficulty,
                kind,
                content,
                mash_type,
                mash_index,
                mash_name,
                goals,
                loc,
            );

            let mut tile = Tile {
                x,
                y,
                knowledge: tile_knowledge,
                content,
                is_boss: false,
                is_quest_target: false,
                hunger: None,
                curio,
                encounter,
                door_to,
            };
            if content.has_battle()
                && (content.is_boss()
                    || mash_type == Some(2)
                    || tile.encounter.as_ref().is_some_and(|e| {
                        e.kind == EncounterKind::Boss
                            || encounter_matches_kill_goal(&e.monster_ids, goals)
                    })
                    || mash_name.is_some_and(|name| mash_name_matches_kill_goal(name, goals)))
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

    Ok(DungeonMap { areas })
}

/// Resolve Darkest Dungeon's traversal-order `areatile` into a canonical `TilePos`
/// (`0..area.tiles.len()`), handling `reversed` corridors and safe fallbacks.
fn resolve_party_pos(
    map: &DungeonMap,
    in_area: &str,
    raw_areatile: Option<usize>,
    entrance: &str,
) -> TilePos {
    let Some(area) = map.areas.get(in_area).filter(|a| !a.tiles.is_empty()) else {
        return TilePos::new(entrance, 0);
    };
    if area.kind == AreaKind::Room {
        return TilePos::new(in_area, 0);
    }
    let len = area.tiles.len();
    let tile = match raw_areatile {
        Some(step) => {
            let clamped = step.min(len - 1);
            if area.reversed {
                len - 1 - clamped
            } else {
                clamped
            }
        }
        None => {
            if area.reversed {
                len - 1
            } else {
                0
            }
        }
    };
    TilePos::new(in_area, tile)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dson::dd_hash_i32;

    fn obj<const N: usize>(fields: [(&str, DsonValue); N]) -> DsonValue {
        DsonValue::Object(fields.into_iter().map(|(k, v)| (k.into(), v)).collect())
    }

    #[test]
    fn decodes_boss_rooms_cleared_final_room_and_reversed_corridor_position() {
        let mut positions = BTreeMap::new();
        let mut events = BTreeMap::new();

        positions.insert(
            "rm_a".into(),
            obj([
                ("kind", DsonValue::from_i32(0)),
                (
                    "tiles",
                    obj([("tile0", obj([("mappos", DsonValue::from_f32_slice(&[0.0, 0.0]))]))]),
                ),
            ]),
        );
        events.insert(
            "rm_a".into(),
            obj([(
                "tiles",
                obj([(
                    "tile0",
                    obj([
                        ("content", DsonValue::from_i32(1)),
                        ("mash_type", DsonValue::from_i32(2)),
                        ("mash_index", DsonValue::from_i32(0)),
                    ]),
                )]),
            )]),
        );

        let mut cr_tiles = BTreeMap::new();
        for i in 0..4 {
            cr_tiles.insert(
                format!("tile{i}"),
                obj([("mappos", DsonValue::from_f32_slice(&[i as f32 + 1.0, 0.0]))]),
            );
        }
        positions.insert(
            "cr_a".into(),
            obj([
                ("kind", DsonValue::from_i32(1)),
                ("tiles", DsonValue::Object(cr_tiles)),
            ]),
        );
        events.insert(
            "cr_a".into(),
            obj([
                ("reversed", DsonValue::Bool(true)),
                ("tiles", DsonValue::Object(BTreeMap::new())),
            ]),
        );

        let map_doc = obj([(
            "base_root",
            obj([(
                "map",
                obj([(
                    "static_dynamic",
                    obj([
                        (
                            "static_save",
                            obj([("base_root", obj([("areas", DsonValue::Object(positions))]))]),
                        ),
                        ("areas", DsonValue::Object(events)),
                    ]),
                )]),
            )]),
        )]);

        let raid_doc = obj([(
            "base_root",
            obj([
                ("in_area", DsonValue::from_str_val("cr_a")),
                ("areatile", DsonValue::from_i32(1)),
                (
                    "raid_instance",
                    obj([
                        ("dungeon", DsonValue::from_str_val("weald")),
                        ("difficulty", DsonValue::from_i32(1)),
                        ("type", DsonValue::from_str_val("kill_boss")),
                        ("goal_ids", DsonValue::from_str_slice(&["kill_hag_A"])),
                    ]),
                ),
            ]),
        )]);

        let mut db = EncounterDb::empty();
        db.load_table_str("weald", 1, "boss: .types cauldron_empty_A hag_A");

        let exp = decode_from_docs(
            Path::new("test_profile"),
            &map_doc,
            Some(&raid_doc),
            &Locale::fallback_only(),
            &db,
        )
        .unwrap();

        // Reversed 4-tile corridor: traversal step 1 -> canonical tile index 2 (`4 - 1 - 1`).
        assert_eq!(exp.party_pos, TilePos::new("cr_a", 2));

        let boss_tile = &exp.map.areas["rm_a"].tiles[0];
        assert!(boss_tile.is_boss);
        assert!(boss_tile.is_quest_target);
        assert_eq!(boss_tile.content, TileContent::BossBattle);
        assert_eq!(
            boss_tile.encounter.as_ref().unwrap().monster_ids,
            ["cauldron_empty_A", "hag_A"]
        );
    }

    #[test]
    fn uncatalogued_curios_preserve_tracker_hints_and_three_of_a_kind_quest_heuristic() {
        let loc = Locale::fallback_only();
        let quest_hash = dd_hash_i32("custom_unknown_quest_prop");
        let tracked_hash = dd_hash_i32("custom_tracked_chest");

        let mut tiles = BTreeMap::new();
        for (i, h) in [quest_hash, quest_hash, quest_hash, tracked_hash]
            .into_iter()
            .enumerate()
        {
            tiles.insert(format!("tile{i}"), obj([("curio_prop", DsonValue::from_i32(h))]));
        }
        let areas = BTreeMap::from([("cr_a".into(), obj([("tiles", DsonValue::Object(tiles))]))]);
        let hints = HashMap::from([(tracked_hash, vec![("铁铲".into(), "loot".into())])]);

        let lookup = resolve_curios(&areas, "gather", &["custom_goal".into()], &hints, &loc);
        assert!(lookup[&quest_hash].is_quest);
        assert_eq!(lookup[&quest_hash].risk, CurioRisk::Quest);
        assert_eq!(
            lookup[&tracked_hash].note.as_deref(),
            Some("存档记录：铁铲→loot")
        );
    }
}
