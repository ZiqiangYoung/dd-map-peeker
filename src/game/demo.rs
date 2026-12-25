use std::collections::BTreeMap;
use std::path::PathBuf;

use crate::dson::dd_hash_i32;
use crate::game::catalog::{CurioRisk, curio_tactic_by_id};
use crate::game::loader::recompute_stats_and_alerts_with_loc;
use crate::game::localization::GameLocalization;
use crate::game::mash::build_encounter_info;
use crate::game::model::{
    Area, AreaKind, CurioInfo, DungeonMap, EncounterInfo, ExpeditionSnapshot, ExpeditionStats,
    HeroInfo, Knowledge, LootItem, SupplyStack, Tile, TileContent,
};

fn make_encounter(
    mash_type: &str,
    mash_index: i32,
    monsters: &[&str],
    loc: &GameLocalization,
) -> EncounterInfo {
    let ids: Vec<String> = monsters.iter().map(|s| (*s).to_string()).collect();
    build_encounter_info(mash_type, Some(mash_index), None, &ids, loc)
}

fn make_curio(id: &str, loc: &GameLocalization) -> CurioInfo {
    let h = dd_hash_i32(id);
    let def = curio_tactic_by_id(id).expect("demo curio id exists in catalog");
    CurioInfo {
        id: Some(def.id.to_string()),
        hash: h,
        name: loc.curio_name(def.id),
        description: loc.curio_description(def.id),
        tip: def.tip.to_string(),
        recommended_supply: def.recommended_supply.map(str::to_string),
        recommended_supply_name: def.recommended_supply.map(|s| loc.supply_name(s)),
        alt_supply: def.alt_supply.map(str::to_string),
        alt_supply_name: def.alt_supply.map(|s| loc.supply_name(s)),
        is_quest: def.risk == CurioRisk::Quest,
        risk: def.risk,
    }
}

/// Build the built-in demo expedition using fallback localization.
pub fn build_demo_expedition() -> ExpeditionSnapshot {
    let loc = GameLocalization::fallback_only();
    build_demo_expedition_with_loc(&loc)
}

/// Build a realistic Ruins (Lv.3 Medium Gather Quest) expedition localized with `loc`,
/// featuring authentic Darkest Dungeon 7-unit room spacing (6-tile corridors: doorway +
/// 4 visible tiles + doorway), a tucked secret room, quest curios, battles, traps,
/// obstacles, hunger checks, Shambler's Altar, and a full 4-hero party.
pub fn build_demo_expedition_with_loc(loc: &GameLocalization) -> ExpeditionSnapshot {
    let mut areas = BTreeMap::new();
    let mut coord_index = BTreeMap::new();

    let mut add_room = |id: &str,
                        mx: f32,
                        my: f32,
                        knowledge: Knowledge,
                        content: TileContent,
                        curio: Option<CurioInfo>,
                        encounter: Option<EncounterInfo>,
                        is_entrance: bool| {
        let is_secret = id.starts_with("sec");
        let gx = mx.round() as i32;
        let gy = my.round() as i32;
        coord_index.insert((gx, gy), (id.to_string(), 0));
        areas.insert(
            id.to_string(),
            Area {
                id: id.to_string(),
                kind: AreaKind::Room,
                knowledge,
                reversed: false,
                is_secret,
                is_entrance,
                tiles: vec![Tile {
                    index: 0,
                    key: "tile0".to_string(),
                    mx,
                    my,
                    gx,
                    gy,
                    knowledge,
                    content,
                    curio,
                    encounter,
                    door_to: None,
                }],
                endpoints: None,
            },
        );
    };

    // Room grid layout (7-unit spacing = 6 corridor tiles: tile0 doorway, 4 visible tiles, tile5 doorway)
    //
    //           [E] ───────── [F] ───────── [G]
    //            │             │             │
    //   [@A] ── [B] ───────── [C] ───────── [D]
    //            │             │  (*)        │
    //           [H] ───────── [I] ───────── [J]
    //
    add_room("rm_a", 0.0, 7.0, Knowledge::Visited, TileContent::EmptyRoom, None, None, true);
    add_room("rm_b", 7.0, 7.0, Knowledge::Visited, TileContent::EmptyRoom, None, None, false);
    add_room(
        "rm_c",
        14.0,
        7.0,
        Knowledge::Scouted,
        TileContent::BattleAndCurio,
        Some(make_curio("holy_fountain", loc)),
        Some(make_encounter(
            "room",
            2,
            &["skeleton_defender_B", "skeleton_common_B", "skeleton_courtier_B", "skeleton_arbalist_B"],
            loc,
        )),
        false,
    );
    add_room(
        "rm_d",
        21.0,
        7.0,
        Knowledge::Unexplored,
        TileContent::BattleAndQuestCurio,
        Some(make_curio("reliquary", loc)),
        Some(make_encounter(
            "room",
            11,
            &["skeleton_captain_B", "skeleton_courtier_B", "skeleton_courtier_B"],
            loc,
        )),
        false,
    );
    add_room(
        "rm_e",
        7.0,
        0.0,
        Knowledge::Scouted,
        TileContent::BattleAndTreasure,
        Some(make_curio("heirloom_chest", loc)),
        Some(make_encounter(
            "room",
            6,
            &["cultist_brawler_B", "cultist_brawler_B", "cultist_witch_B", "cultist_witch_B"],
            loc,
        )),
        false,
    );
    add_room(
        "rm_f",
        14.0,
        0.0,
        Knowledge::Unexplored,
        TileContent::Curio,
        Some(make_curio("altar_of_light", loc)),
        None,
        false,
    );
    add_room(
        "rm_g",
        21.0,
        0.0,
        Knowledge::Unexplored,
        TileContent::BattleAndQuestCurio,
        Some(make_curio("reliquary", loc)),
        Some(make_encounter(
            "room",
            14,
            &["gargoyle_B", "ghoul_B", "gargoyle_B"],
            loc,
        )),
        false,
    );
    add_room(
        "rm_h",
        7.0,
        14.0,
        Knowledge::Unexplored,
        TileContent::Battle,
        None,
        Some(make_encounter(
            "room",
            8,
            &["skeleton_defender_B", "skeleton_defender_B", "skeleton_arbalist_B", "skeleton_arbalist_B"],
            loc,
        )),
        false,
    );
    add_room(
        "rm_i",
        14.0,
        14.0,
        Knowledge::Unexplored,
        TileContent::Curio,
        Some(make_curio("confession_booth", loc)),
        None,
        false,
    );
    add_room(
        "rm_j",
        21.0,
        14.0,
        Knowledge::Unexplored,
        TileContent::BattleAndTreasure,
        Some(make_curio("locked_display_cabinet", loc)),
        Some(make_encounter(
            "room",
            19,
            &["brigand_blood_B", "brigand_cutthroat_B", "brigand_fusilier_B"],
            loc,
        )),
        false,
    );
    // Secret room tucked near cr_i (authentic .5 offset like real DD maps!)
    add_room(
        "sec0",
        17.5,
        10.5,
        Knowledge::Hidden,
        TileContent::SecretTreasure,
        Some(make_curio("secret_stash", loc)),
        None,
        false,
    );

    type CorridorEvent<'a> = (
        usize,
        TileContent,
        Option<CurioInfo>,
        Option<EncounterInfo>,
        Option<&'a str>,
    );

    #[allow(clippy::too_many_arguments)]
    let mut add_corridor = |id: &str,
                            end_a: &str,
                            end_b: &str,
                            knowledge: Knowledge,
                            coords: &[(f32, f32)],
                            events: &[CorridorEvent<'_>]| {
        let mut tiles = Vec::with_capacity(coords.len());
        for (idx, &(mx, my)) in coords.iter().enumerate() {
            let mut content = TileContent::Empty;
            let mut curio = None;
            let mut encounter = None;
            let mut door_to = if idx == 0 {
                Some(end_a.to_string())
            } else if idx + 1 == coords.len() {
                Some(end_b.to_string())
            } else {
                None
            };

            if let Some((_, c, cur, enc, door)) = events.iter().find(|(i, _, _, _, _)| *i == idx) {
                content = *c;
                curio = cur.clone();
                encounter = enc.clone();
                if let Some(d) = door {
                    door_to = Some((*d).to_string());
                }
            }

            let gx = mx.round() as i32;
            let gy = my.round() as i32;
            coord_index.insert((gx, gy), (id.to_string(), idx));
            tiles.push(Tile {
                index: idx,
                key: format!("tile{idx}"),
                mx,
                my,
                gx,
                gy,
                knowledge,
                content,
                curio,
                encounter,
                door_to,
            });
        }
        areas.insert(
            id.to_string(),
            Area {
                id: id.to_string(),
                kind: AreaKind::Corridor,
                knowledge,
                reversed: false,
                is_secret: false,
                is_entrance: false,
                tiles,
                endpoints: Some((end_a.to_string(), end_b.to_string())),
            },
        );
    };

    // Corridors (6 tiles each: tile0 doorway, tile1..tile4 visible interior, tile5 doorway)
    add_corridor(
        "cr_a",
        "rm_a",
        "rm_b",
        Knowledge::Visited,
        &[(1.0, 7.0), (2.0, 7.0), (3.0, 7.0), (4.0, 7.0), (5.0, 7.0), (6.0, 7.0)],
        &[(2, TileContent::Curio, Some(make_curio("sconce", loc)), None, None)],
    );
    add_corridor(
        "cr_b",
        "rm_b",
        "rm_c",
        Knowledge::Scouted,
        &[(8.0, 7.0), (9.0, 7.0), (10.0, 7.0), (11.0, 7.0), (12.0, 7.0), (13.0, 7.0)],
        &[
            (1, TileContent::Trap, None, None, None),
            (
                3,
                TileContent::Battle,
                None,
                Some(make_encounter(
                    "hall",
                    4,
                    &["skeleton_common_B", "skeleton_common_B", "skeleton_courtier_B"],
                    loc,
                )),
                None,
            ),
            (4, TileContent::Curio, Some(make_curio("decorative_urn", loc)), None, None),
        ],
    );
    add_corridor(
        "cr_c",
        "rm_c",
        "rm_d",
        Knowledge::Unexplored,
        &[(15.0, 7.0), (16.0, 7.0), (17.0, 7.0), (18.0, 7.0), (19.0, 7.0), (20.0, 7.0)],
        &[
            (2, TileContent::Obstacle, None, None, None),
            (4, TileContent::Curio, Some(make_curio("alchemy_table", loc)), None, None),
        ],
    );
    add_corridor(
        "cr_d",
        "rm_b",
        "rm_e",
        Knowledge::Scouted,
        &[(7.0, 6.0), (7.0, 5.0), (7.0, 4.0), (7.0, 3.0), (7.0, 2.0), (7.0, 1.0)],
        &[
            (2, TileContent::HungerCheck, None, None, None),
            (4, TileContent::Curio, Some(make_curio("suit_of_armor", loc)), None, None),
        ],
    );
    add_corridor(
        "cr_e",
        "rm_e",
        "rm_f",
        Knowledge::Unexplored,
        &[(8.0, 0.0), (9.0, 0.0), (10.0, 0.0), (11.0, 0.0), (12.0, 0.0), (13.0, 0.0)],
        &[
            (
                2,
                TileContent::Battle,
                None,
                Some(make_encounter(
                    "hall",
                    18,
                    &["spider_webber_B", "spider_webber_B", "spider_spitter_B", "spider_spitter_B"],
                    loc,
                )),
                None,
            ),
            (4, TileContent::Curio, Some(make_curio("reliquary", loc)), None, None),
        ],
    );
    add_corridor(
        "cr_f",
        "rm_f",
        "rm_g",
        Knowledge::Unexplored,
        &[(15.0, 0.0), (16.0, 0.0), (17.0, 0.0), (18.0, 0.0), (19.0, 0.0), (20.0, 0.0)],
        &[
            (2, TileContent::Trap, None, None, None),
            (4, TileContent::Obstacle, None, None, None),
        ],
    );
    add_corridor(
        "cr_g",
        "rm_c",
        "rm_f",
        Knowledge::Unexplored,
        &[(14.0, 6.0), (14.0, 5.0), (14.0, 4.0), (14.0, 3.0), (14.0, 2.0), (14.0, 1.0)],
        &[(3, TileContent::Curio, Some(make_curio("shamblers_altar", loc)), None, None)],
    );
    add_corridor(
        "cr_h",
        "rm_b",
        "rm_h",
        Knowledge::Unexplored,
        &[(7.0, 8.0), (7.0, 9.0), (7.0, 10.0), (7.0, 11.0), (7.0, 12.0), (7.0, 13.0)],
        &[
            (2, TileContent::Curio, Some(make_curio("iron_maiden", loc)), None, None),
            (
                4,
                TileContent::Battle,
                None,
                Some(make_encounter(
                    "hall",
                    12,
                    &["skeleton_common_B", "cultist_brawler_B", "cultist_witch_B"],
                    loc,
                )),
                None,
            ),
        ],
    );
    add_corridor(
        "cr_i",
        "rm_c",
        "rm_i",
        Knowledge::Unexplored,
        &[(14.0, 8.0), (14.0, 9.0), (14.0, 10.0), (14.0, 11.0), (14.0, 12.0), (14.0, 13.0)],
        &[
            (1, TileContent::HungerCheck, None, None, None),
            (3, TileContent::SecretEntrance, None, None, Some("sec0")),
        ],
    );
    add_corridor(
        "cr_j",
        "rm_h",
        "rm_i",
        Knowledge::Unexplored,
        &[(8.0, 14.0), (9.0, 14.0), (10.0, 14.0), (11.0, 14.0), (12.0, 14.0), (13.0, 14.0)],
        &[(3, TileContent::Curio, Some(make_curio("locked_sarcophagus", loc)), None, None)],
    );
    add_corridor(
        "cr_k",
        "rm_i",
        "rm_j",
        Knowledge::Unexplored,
        &[(15.0, 14.0), (16.0, 14.0), (17.0, 14.0), (18.0, 14.0), (19.0, 14.0), (20.0, 14.0)],
        &[
            (2, TileContent::Obstacle, None, None, None),
            (4, TileContent::Trap, None, None, None),
        ],
    );
    add_corridor(
        "cr_l",
        "rm_d",
        "rm_j",
        Knowledge::Unexplored,
        &[(21.0, 8.0), (21.0, 9.0), (21.0, 10.0), (21.0, 11.0), (21.0, 12.0), (21.0, 13.0)],
        &[(
            2,
            TileContent::Battle,
            None,
            Some(make_encounter(
                "hall",
                25,
                &["skeleton_defender_B", "skeleton_courtier_B", "madman_B"],
                loc,
            )),
            None,
        )],
    );
    add_corridor(
        "cr_m",
        "rm_g",
        "rm_d",
        Knowledge::Unexplored,
        &[(21.0, 1.0), (21.0, 2.0), (21.0, 3.0), (21.0, 4.0), (21.0, 5.0), (21.0, 6.0)],
        &[(3, TileContent::Curio, Some(make_curio("crate", loc)), None, None)],
    );

    let supply_pairs = [
        ("food", 10),
        ("torch", 9),
        ("shovel", 2),
        ("skeleton_key", 2),
        ("holy_water", 3),
        ("medicinal_herbs", 2),
        ("bandage", 2),
        ("firewood", 1),
    ];
    let mut supplies = BTreeMap::new();
    for (id, amount) in supply_pairs {
        supplies.insert(
            id.to_string(),
            SupplyStack {
                id: id.to_string(),
                name_zh: loc.supply_name(id),
                amount,
            },
        );
    }

    let party = vec![
        HeroInfo {
            id: 1,
            name: "雷纳德 (Reynauld)".into(),
            class_zh: loc.hero_class_name("crusader"),
            class_id: "crusader".into(),
            colour_variation: 0,
            hp: Some(46.0),
            max_hp: Some(47.0),
            stress: Some(18.0),
        },
        HeroInfo {
            id: 2,
            name: "迪斯马斯 (Dismas)".into(),
            class_zh: loc.hero_class_name("highwayman"),
            class_id: "highwayman".into(),
            colour_variation: 0,
            hp: Some(33.0),
            max_hp: Some(33.0),
            stress: Some(34.0),
        },
        HeroInfo {
            id: 3,
            name: "帕拉塞尔苏斯".into(),
            class_zh: loc.hero_class_name("plague_doctor"),
            class_id: "plague_doctor".into(),
            colour_variation: 1,
            hp: Some(28.0),
            max_hp: Some(30.0),
            stress: Some(22.0),
        },
        HeroInfo {
            id: 4,
            name: "朱妮娅".into(),
            class_zh: loc.hero_class_name("vestal"),
            class_id: "vestal".into(),
            colour_variation: 2,
            hp: Some(31.0),
            max_hp: Some(34.0),
            stress: Some(64.0),
        },
    ];

    let mut snap = ExpeditionSnapshot {
        profile_label: "DEMO · 演示远征".into(),
        profile_dir: PathBuf::from("<built-in demo>"),
        is_demo: true,
        dungeon_id: "crypts".into(),
        dungeon_name: loc.dungeon_name("crypts"),
        difficulty: 3,
        difficulty_name: loc.difficulty_name(3),
        length: 2,
        length_name: loc.length_name(2),
        quest_type: "gather".into(),
        quest_type_name: loc.quest_type_name("gather"),
        goal_ids: vec!["holy_relic".into()],
        in_area: "rm_b".into(),
        in_tile_index: Some(0),
        last_room_id: None,
        in_battle: false,
        entrance_id: "rm_a".into(),
        party,
        supplies,
        extra_loot: vec![
            LootItem {
                name_zh: loc.loot_name("gold", "gold"),
                item_type: "gold".into(),
                id: "gold".into(),
                amount: 3250,
            },
            LootItem {
                name_zh: loc.loot_name("heirloom", "bust"),
                item_type: "heirloom".into(),
                id: "bust".into(),
                amount: 6,
            },
            LootItem {
                name_zh: loc.loot_name("gem", "emerald"),
                item_type: "gem".into(),
                id: "emerald".into(),
                amount: 2,
            },
        ],
        map: DungeonMap {
            width: 22,
            height: 15,
            bounds_w: 21.0,
            bounds_h: 14.0,
            min_x: 0.0,
            min_y: 0.0,
            areas,
            coord_index,
        },
        stats: ExpeditionStats::default(),
        alerts: Vec::new(),
    };

    recompute_stats_and_alerts_with_loc(&mut snap, loc);
    snap
}
