use std::collections::BTreeMap;
use std::path::PathBuf;

use crate::dson::dd_hash_i32;
use crate::game::catalog::{curio_catalog_by_hash, supply_name};
use crate::game::loader::recompute_stats_and_alerts;
use crate::game::model::{
    Area, AreaKind, CurioInfo, DungeonMap, ExpeditionSnapshot, ExpeditionStats, HeroInfo,
    Knowledge, LootItem, SupplyStack, Tile, TileContent,
};

fn make_curio(id: &str) -> CurioInfo {
    let h = dd_hash_i32(id);
    let def = curio_catalog_by_hash()
        .get(&h)
        .expect("demo curio id exists in catalog");
    CurioInfo {
        hash: h,
        name: def.name_zh.to_string(),
        tip: def.tip.to_string(),
        recommended_supply: def.recommended_supply.map(str::to_string),
        alt_supply: def.alt_supply.map(str::to_string),
        is_quest: def.name_zh.starts_with('★'),
        risk: def.risk,
    }
}

/// Build an atmospheric, realistic Ruins (Lv.3 Medium Gather Quest) expedition
/// with branching corridors, a secret room, quest curios, battles, traps,
/// obstacles, hunger checks, Shambler's Altar, and a full 4-hero party.
pub fn build_demo_expedition() -> ExpeditionSnapshot {
    let mut areas = BTreeMap::new();
    let mut coord_index = BTreeMap::new();

    let mut add_room = |id: &str,
                        gx: i32,
                        gy: i32,
                        knowledge: Knowledge,
                        content: TileContent,
                        curio: Option<CurioInfo>,
                        is_entrance: bool| {
        let is_secret = id.starts_with("sec");
        coord_index.insert((gx, gy), (id.to_string(), 0));
        areas.insert(
            id.to_string(),
            Area {
                id: id.to_string(),
                kind: AreaKind::Room,
                knowledge,
                is_secret,
                is_entrance,
                tiles: vec![Tile {
                    index: 0,
                    key: "tile0".to_string(),
                    gx,
                    gy,
                    content,
                    curio,
                    door_to: None,
                }],
                endpoints: None,
            },
        );
    };

    // Room grid layout (5-unit spacing between rooms, realistic DD topology)
    //
    //         [E] ─────── [F] ─────── [G]
    //          │           │           │
    //   [@A] ─[B] ─────── [C] ─────── [D]
    //          │           │   (*)     │
    //         [H] ─────── [I] ─────── [J]
    //
    add_room("rm_a", 0, 5, Knowledge::Visited, TileContent::EmptyRoom, None, true);
    add_room("rm_b", 5, 5, Knowledge::Visited, TileContent::EmptyRoom, None, false);
    add_room(
        "rm_c",
        10,
        5,
        Knowledge::Scouted,
        TileContent::BattleAndCurio,
        Some(make_curio("holy_fountain")),
        false,
    );
    add_room(
        "rm_d",
        15,
        5,
        Knowledge::Unexplored,
        TileContent::BattleAndQuestCurio,
        Some(make_curio("holy_relic")),
        false,
    );
    add_room(
        "rm_e",
        5,
        0,
        Knowledge::Scouted,
        TileContent::BattleAndTreasure,
        Some(make_curio("heirloom_chest")),
        false,
    );
    add_room(
        "rm_f",
        10,
        0,
        Knowledge::Unexplored,
        TileContent::Curio,
        Some(make_curio("altar_of_light")),
        false,
    );
    add_room(
        "rm_g",
        15,
        0,
        Knowledge::Unexplored,
        TileContent::BattleAndQuestCurio,
        Some(make_curio("holy_relic")),
        false,
    );
    add_room(
        "rm_h",
        5,
        10,
        Knowledge::Unexplored,
        TileContent::Battle,
        None,
        false,
    );
    add_room(
        "rm_i",
        10,
        10,
        Knowledge::Unexplored,
        TileContent::Curio,
        Some(make_curio("confession_booth")),
        false,
    );
    add_room(
        "rm_j",
        15,
        10,
        Knowledge::Unexplored,
        TileContent::BattleAndTreasure,
        Some(make_curio("locked_display_cabinet")),
        false,
    );
    // Secret room tucked near cr_i
    add_room(
        "sec0",
        12,
        8,
        Knowledge::Hidden,
        TileContent::SecretTreasure,
        Some(make_curio("secret_stash")),
        false,
    );

    #[allow(clippy::too_many_arguments)]
    let mut add_corridor = |id: &str,
                            end_a: &str,
                            end_b: &str,
                            knowledge: Knowledge,
                            coords: &[(i32, i32)],
                            events: &[(usize, TileContent, Option<CurioInfo>, Option<&str>)]| {
        let mut tiles = Vec::with_capacity(coords.len());
        for (idx, &(gx, gy)) in coords.iter().enumerate() {
            let mut content = TileContent::Empty;
            let mut curio = None;
            let mut door_to = if idx == 0 {
                Some(end_a.to_string())
            } else if idx + 1 == coords.len() {
                Some(end_b.to_string())
            } else {
                None
            };

            if let Some((_, c, cur, door)) = events.iter().find(|(i, _, _, _)| *i == idx) {
                content = *c;
                curio = cur.clone();
                if let Some(d) = door {
                    door_to = Some((*d).to_string());
                }
            }

            coord_index.insert((gx, gy), (id.to_string(), idx));
            tiles.push(Tile {
                index: idx,
                key: format!("tile{idx}"),
                gx,
                gy,
                content,
                curio,
                door_to,
            });
        }
        areas.insert(
            id.to_string(),
            Area {
                id: id.to_string(),
                kind: AreaKind::Corridor,
                knowledge,
                is_secret: false,
                is_entrance: false,
                tiles,
                endpoints: Some((end_a.to_string(), end_b.to_string())),
            },
        );
    };

    // Corridors
    add_corridor(
        "cr_a",
        "rm_a",
        "rm_b",
        Knowledge::Visited,
        &[(1, 5), (2, 5), (3, 5), (4, 5)],
        &[(1, TileContent::Curio, Some(make_curio("sconce")), None)],
    );
    add_corridor(
        "cr_b",
        "rm_b",
        "rm_c",
        Knowledge::Scouted,
        &[(6, 5), (7, 5), (8, 5), (9, 5)],
        &[
            (1, TileContent::Trap, None, None),
            (2, TileContent::Battle, None, None),
            (3, TileContent::Curio, Some(make_curio("decorative_urn")), None),
        ],
    );
    add_corridor(
        "cr_c",
        "rm_c",
        "rm_d",
        Knowledge::Unexplored,
        &[(11, 5), (12, 5), (13, 5), (14, 5)],
        &[
            (1, TileContent::Obstacle, None, None),
            (2, TileContent::Curio, Some(make_curio("alchemy_table")), None),
        ],
    );
    add_corridor(
        "cr_d",
        "rm_b",
        "rm_e",
        Knowledge::Scouted,
        &[(5, 4), (5, 3), (5, 2), (5, 1)],
        &[
            (1, TileContent::HungerCheck, None, None),
            (2, TileContent::Curio, Some(make_curio("suit_of_armor")), None),
        ],
    );
    add_corridor(
        "cr_e",
        "rm_e",
        "rm_f",
        Knowledge::Unexplored,
        &[(6, 0), (7, 0), (8, 0), (9, 0)],
        &[
            (1, TileContent::Battle, None, None),
            (2, TileContent::Curio, Some(make_curio("holy_relic")), None),
        ],
    );
    add_corridor(
        "cr_f",
        "rm_f",
        "rm_g",
        Knowledge::Unexplored,
        &[(11, 0), (12, 0), (13, 0), (14, 0)],
        &[
            (1, TileContent::Trap, None, None),
            (2, TileContent::Obstacle, None, None),
        ],
    );
    add_corridor(
        "cr_g",
        "rm_c",
        "rm_f",
        Knowledge::Unexplored,
        &[(10, 4), (10, 3), (10, 2), (10, 1)],
        &[(2, TileContent::Curio, Some(make_curio("shamblers_altar")), None)],
    );
    add_corridor(
        "cr_h",
        "rm_b",
        "rm_h",
        Knowledge::Unexplored,
        &[(5, 6), (5, 7), (5, 8), (5, 9)],
        &[
            (1, TileContent::Curio, Some(make_curio("iron_maiden")), None),
            (2, TileContent::Battle, None, None),
        ],
    );
    add_corridor(
        "cr_i",
        "rm_c",
        "rm_i",
        Knowledge::Unexplored,
        &[(10, 6), (10, 7), (10, 8), (10, 9)],
        &[
            (1, TileContent::HungerCheck, None, None),
            (2, TileContent::SecretEntrance, None, Some("sec0")),
        ],
    );
    add_corridor(
        "cr_j",
        "rm_h",
        "rm_i",
        Knowledge::Unexplored,
        &[(6, 10), (7, 10), (8, 10), (9, 10)],
        &[(2, TileContent::Curio, Some(make_curio("locked_sarcophagus")), None)],
    );
    add_corridor(
        "cr_k",
        "rm_i",
        "rm_j",
        Knowledge::Unexplored,
        &[(11, 10), (12, 10), (13, 10), (14, 10)],
        &[
            (1, TileContent::Obstacle, None, None),
            (2, TileContent::Trap, None, None),
        ],
    );
    add_corridor(
        "cr_l",
        "rm_d",
        "rm_j",
        Knowledge::Unexplored,
        &[(15, 6), (15, 7), (15, 8), (15, 9)],
        &[(1, TileContent::Battle, None, None)],
    );
    add_corridor(
        "cr_m",
        "rm_g",
        "rm_d",
        Knowledge::Unexplored,
        &[(15, 1), (15, 2), (15, 3), (15, 4)],
        &[(2, TileContent::Curio, Some(make_curio("crate")), None)],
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
                name_zh: supply_name(id).to_string(),
                amount,
            },
        );
    }

    let party = vec![
        HeroInfo {
            id: 1,
            name: "雷纳德 (Reynauld)".into(),
            class_id: "crusader".into(),
            class_zh: "十字军".into(),
            hp: Some(46.0),
            stress: Some(18.0),
        },
        HeroInfo {
            id: 2,
            name: "迪斯马斯 (Dismas)".into(),
            class_id: "highwayman".into(),
            class_zh: "强盗".into(),
            hp: Some(33.0),
            stress: Some(34.0),
        },
        HeroInfo {
            id: 3,
            name: "帕拉塞尔苏斯".into(),
            class_id: "plague_doctor".into(),
            class_zh: "瘟疫医生".into(),
            hp: Some(28.0),
            stress: Some(22.0),
        },
        HeroInfo {
            id: 4,
            name: "朱妮娅".into(),
            class_id: "vestal".into(),
            class_zh: "修女".into(),
            hp: Some(31.0),
            stress: Some(64.0),
        },
    ];

    let mut snap = ExpeditionSnapshot {
        profile_label: "DEMO · 演示远征".into(),
        profile_dir: PathBuf::from("<built-in demo>"),
        is_demo: true,
        dungeon_id: "crypts".into(),
        dungeon_name: "遗迹 · Ruins".into(),
        difficulty: 3,
        difficulty_name: "老兵 Lv.3".into(),
        length: 2,
        length_name: "中型".into(),
        quest_type: "gather".into(),
        quest_type_name: "收集任务物品".into(),
        goal_ids: vec!["holy_relic".into()],
        in_area: "rm_b".into(),
        in_tile_index: Some(0),
        entrance_id: "rm_a".into(),
        torchlight: 82.0,
        party,
        supplies,
        extra_loot: vec![
            LootItem {
                item_type: "gold".into(),
                id: "gold".into(),
                amount: 3250,
            },
            LootItem {
                item_type: "heirloom".into(),
                id: "bust".into(),
                amount: 6,
            },
            LootItem {
                item_type: "gem".into(),
                id: "emerald".into(),
                amount: 2,
            },
        ],
        map: DungeonMap {
            width: 16,
            height: 11,
            min_x: 0.0,
            min_y: 0.0,
            areas,
            coord_index,
        },
        stats: ExpeditionStats::default(),
        alerts: Vec::new(),
    };

    recompute_stats_and_alerts(&mut snap);
    snap
}
