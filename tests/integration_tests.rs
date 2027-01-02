use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::time::Duration;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use tower::ServiceExt;

use dd_map_peeker::data::GameData;
use dd_map_peeker::data::assets::AssetStore;
use dd_map_peeker::data::curios::{CURIO_DEFS, OutcomeTone, curio_by_id};
use dd_map_peeker::data::encounters::{EncounterDb, EncounterKind};
use dd_map_peeker::data::locale::Locale;
use dd_map_peeker::dson::dd_hash_i32;
use dd_map_peeker::expedition::analyze::{analyze_expedition, annotate_hunger};
use dd_map_peeker::expedition::demo::{build_demo, build_demo_with_locale};
use dd_map_peeker::expedition::plan::{PlanMode, RoutePlan, TileAction};
use dd_map_peeker::expedition::{
    AreaKind, Curio, HungerStatus, TileContent, TileHunger, TilePos,
};
use dd_map_peeker::server::build_router;
use dd_map_peeker::server::session::Session;

#[test]
fn demo_battles_preserve_individual_enemy_ranks_and_compact_slots() {
    let game = GameData::offline();
    let exp = build_demo(&game);

    let ranks = |area: &str, tile: usize| {
        let enc = exp.map.areas[area].tiles[tile].encounter.as_ref().unwrap();
        enc.slots
            .iter()
            .map(|e| (e.sprite_id.as_str(), e.rank, e.rank_end(), e.span))
            .collect::<Vec<_>>()
    };

    assert_eq!(
        ranks("rm_g", 0),
        [
            ("gargoyle", 1, 1, 1),
            ("ghoul", 2, 3, 2),
            ("gargoyle", 4, 4, 1),
        ]
    );
    assert_eq!(
        ranks("rm_d", 0),
        [
            ("skeleton_captain", 1, 2, 2),
            ("skeleton_courtier", 3, 3, 1),
            ("skeleton_courtier", 4, 4, 1),
        ]
    );
    assert_eq!(
        ranks("rm_j", 0),
        [
            ("brigand_blood", 1, 2, 2),
            ("brigand_cutthroat", 3, 3, 1),
            ("brigand_fusilier", 4, 4, 1),
        ]
    );
    assert_eq!(
        ranks("cr_b", 3),
        [
            ("skeleton_common", 1, 1, 1),
            ("skeleton_common", 2, 2, 1),
            ("skeleton_courtier", 3, 3, 1),
        ]
    );
}

#[test]
fn demo_expedition_progress_markers_and_alerts_are_authoritative() {
    let exp = build_demo(&GameData::offline());

    assert_eq!(exp.progress.total, 10);
    assert_eq!(exp.progress.visited, 2);

    // Every battle tile carries a non-empty slot formation; non-battle tiles have none.
    let mut battle_count = 0;
    let mut quest_targets = Vec::new();
    for area in exp.map.areas.values() {
        for (idx, tile) in area.tiles.iter().enumerate() {
            if tile.is_quest_target {
                quest_targets.push((area.id.as_str(), idx));
            }
            if tile.content.has_battle() {
                battle_count += 1;
                let enc = tile.encounter.as_ref().expect("battle tile encounter");
                assert!(!enc.slots.is_empty());
                assert!(!enc.summary().is_empty());
            } else {
                assert!(tile.encounter.is_none());
            }
        }
    }
    assert_eq!(battle_count, 10);
    assert_eq!(quest_targets, [("cr_e", 4), ("rm_d", 0), ("rm_g", 0)]);

    // Treasure curios are flagged directly by the domain layer (no hardcoded JS set needed).
    assert!(exp.map.areas["rm_e"].tiles[0].curio.as_ref().unwrap().is_treasure);
    assert!(!exp.map.areas["rm_c"].tiles[0].curio.as_ref().unwrap().is_treasure);

    // Shovel deficit alert points directly to `TilePos("cr_c", 2)`.
    let shovel_alert = exp
        .alerts
        .iter()
        .find(|a| a.detail.contains("铁铲短缺"))
        .expect("shovel deficit alert");
    assert_eq!(shovel_alert.target, Some(TilePos::new("cr_c", 2)));
    assert!(shovel_alert.chip.contains("2/3"));

    // Secret room alert targets the corridor secret door `TilePos("cr_i", 3)`.
    let secret_alert = exp
        .alerts
        .iter()
        .find(|a| a.detail.contains("隐藏房间"))
        .expect("secret room alert");
    assert_eq!(secret_alert.target, Some(TilePos::new("cr_i", 3)));

    assert_eq!(exp.party[0].max_hp, Some(47.0));
    assert_eq!(exp.party[2].max_hp, Some(30.0));
}

#[test]
fn hunger_bfs_handles_free_origin_return_secret_doors_and_food_warnings() {
    let loc = Locale::fallback_only();
    let mut exp = build_demo_with_locale(&loc);
    exp.party_pos = TilePos::new("cr_b", 3);
    exp.hunger_buffer = 1;
    exp.supplies.get_mut("food").unwrap().amount = 0;

    analyze_expedition(&mut exp, &loc);
    assert_eq!(
        exp.map.areas["cr_d"].tiles[2].hunger,
        Some(TileHunger {
            status: HungerStatus::Buffered,
            min_rooms: 0,
            buffer_on_arrival: 1,
        })
    );
    assert!(exp.map.areas["cr_i"].tiles[1].is_active_hunger());
    assert_eq!(exp.map.areas["cr_i"].tiles[1].hunger.unwrap().min_rooms, 1);

    let food_alert = exp
        .alerts
        .iter()
        .find(|a| a.detail.contains("饥饿"))
        .expect("active hunger check triggers food alert");
    assert_eq!(food_alert.target, Some(TilePos::new("cr_i", 1)));
    assert!(food_alert.detail.contains("约需 4 份"));

    // 4 rations cover the single active check even when another buffered check exists.
    exp.supplies.get_mut("food").unwrap().amount = 4;
    analyze_expedition(&mut exp, &loc);
    assert!(!exp.alerts.iter().any(|a| a.detail.contains("饥饿")));

    // Secret door shortcut from `sec0` reaches `cr_i` without entering any room.
    exp.party_pos = TilePos::new("sec0", 0);
    annotate_hunger(&mut exp);
    assert_eq!(
        exp.map.areas["cr_i"].tiles[1].hunger.unwrap().status,
        HungerStatus::Buffered
    );
}

#[test]
fn asset_store_provides_safe_fallbacks_and_blocks_path_traversal() {
    let store = AssetStore::new(None);
    assert!(!store.map_icon("room_battle").unwrap().bytes.is_empty());
    assert!(!store.supply_icon("shovel").unwrap().bytes.is_empty());
    assert!(!store.hero_portrait("crusader", 0).unwrap().bytes.is_empty());

    assert!(store.map_icon("../Cargo.toml").is_none());
    assert!(store.supply_icon("../../etc/passwd").is_none());
    assert!(store.hero_portrait("../secret", 0).is_none());
}

#[test]
fn route_plan_serializes_canonical_tile_pos_and_actions() {
    use serde_json::json;

    let pos = TilePos::new("cr_b", 3);
    let expected = json!({"area": "cr_b", "tile": 3});
    let plan = RoutePlan {
        path: vec![pos.clone()],
        actions: vec![
            TileAction::Objective { pos: pos.clone() },
            TileAction::Curio {
                pos,
                supply: Some("holy_water".into()),
            },
        ],
    };
    assert_eq!(
        serde_json::to_value(plan).unwrap(),
        json!({
            "path": [expected],
            "actions": [
                {"kind": "objective", "pos": expected},
                {"kind": "curio", "pos": expected, "supply": "holy_water"}
            ]
        })
    );
}

#[tokio::test]
async fn web_router_serves_es_modules_session_profiles_plan_and_assets() {
    let game = GameData::offline();
    let session = Session::new(None, true, Duration::from_secs(1), game);
    let app = build_router(session);

    // 1. Index HTML & ES Modules
    let resp = app
        .clone()
        .oneshot(Request::builder().uri("/").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let body = axum::body::to_bytes(resp.into_body(), 128 * 1024)
        .await
        .unwrap();
    let html = std::str::from_utf8(&body).unwrap();
    assert!(html.contains(r#"src="/static/vendor/NoSleep.min.js""#));
    assert!(html.contains(r#"type="module" src="/static/js/app.js""#));
    for mode in ["fastest", "safe", "bounty"] {
        assert!(html.contains(&format!(r#"data-plan-btn="{mode}""#)));
    }

    for path in [
        "/static/style.css",
        "/static/vendor/NoSleep.min.js",
        "/static/js/app.js",
        "/static/js/store.js",
        "/static/js/camera.js",
        "/static/js/canvas.js",
        "/static/js/ui.js",
        "/static/js/monsters.js",
    ] {
        let resp = app
            .clone()
            .oneshot(Request::builder().uri(path).body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK, "{path}");
    }

    // 2. Session JSON API (lean frame, decoupled from disk profile scan)
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/session")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let body = axum::body::to_bytes(resp.into_body(), 2 * 1024 * 1024)
        .await
        .unwrap();
    let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(json["status"]["kind"], "active");
    assert!(json.get("profiles").is_none(), "profiles decoupled from hot frame");

    let exp = &json["status"]["expedition"];
    assert_eq!(exp["dungeon"]["id"], "crypts");
    assert_eq!(exp["party_pos"], serde_json::json!({"area": "rm_b", "tile": 0}));
    assert!(exp.get("stats").is_none(), "redundant ObjectiveRef lists removed");

    let enc = &exp["map"]["areas"]["rm_g"]["tiles"][0]["encounter"];
    assert_eq!(enc["kind"], "room");
    assert_eq!(
        enc["slots"][1],
        serde_json::json!({
            "id": "ghoul_B",
            "sprite_id": "ghoul",
            "name": "食尸鬼",
            "rank": 2,
            "span": 2,
        })
    );

    // 3. On-demand `/api/profiles` endpoint
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/profiles")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);

    // 4. Plan queries & security checks
    for (uri, expected) in [
        ("/api/plan?mode=fastest", StatusCode::OK),
        ("/api/plan?mode=safe", StatusCode::OK),
        ("/api/plan?mode=bounty", StatusCode::OK),
        ("/api/plan", StatusCode::BAD_REQUEST),
        ("/api/plan?mode=unknown", StatusCode::BAD_REQUEST),
        ("/assets/map/indicator", StatusCode::OK),
        ("/assets/backdrop/crypts", StatusCode::OK),
        ("/assets/monster/ghoul_B", StatusCode::OK),
        ("/assets/monster/..%2Fghoul/idle", StatusCode::NOT_FOUND),
        ("/assets/supply/..%2F..%2Fetc%2Fpasswd", StatusCode::NOT_FOUND),
    ] {
        let resp = app
            .clone()
            .oneshot(Request::builder().uri(uri).body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(resp.status(), expected, "{uri}");
    }
}

#[test]
fn curio_catalog_has_factual_outcomes_and_complete_probabilities() {
    let loc = Locale::fallback_only();
    let forbidden = [
        "务必", "建议", "极易", "勿用", "手贱", "极佳", "推荐", "不要点燃", "谨慎互动", "★", "⚠",
    ];
    for def in CURIO_DEFS {
        let id = def.id;
        assert_eq!(loc.curio_id_from_hash(dd_hash_i32(id)), Some(id));
        assert!(!def.interactions.is_empty(), "{id}");
        let info = Curio::from_catalog(id, dd_hash_i32(id), &loc).unwrap();
        let serialized = serde_json::to_string(&info).unwrap();
        for phrase in forbidden {
            assert!(!serialized.contains(phrase), "{id}: {phrase}");
        }
        let mut triggers = std::collections::HashSet::new();
        for row in def.interactions {
            assert!(triggers.insert((row.supply_id, row.trigger_label)), "{id}");
            let mut total = 0.0;
            for outcome in row.outcomes {
                let (chance, effect) = outcome.text.split_once("% ").expect("probability prefix");
                let percent = chance.parse::<f64>().unwrap();
                assert!(percent > 0.0 && !effect.is_empty(), "{id}: {outcome:?}");
                total += percent;
            }
            let tolerance = row.outcomes.len() as f64 * 0.05 + 1e-9;
            assert!((total - 100.0).abs() <= tolerance, "{id}: {total}% {row:?}");
        }
    }
}

#[test]
fn localization_enforces_three_tier_priority_across_expedition() {
    let mut loc = Locale::fallback_only();
    loc.load_xml_str(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<root>
  <language id="schinese">
    <entry id="hero_class_name_crusader"><![CDATA[官方十字军]]></entry>
    <entry id="str_curio_title_holy_fountain"><![CDATA[官方圣泉]]></entry>
    <entry id="str_curio_content_holy_fountain"><![CDATA[以神圣意图装饰的喷泉]]></entry>
    <entry id="str_inventory_title_supplyshovel"><![CDATA[官方铁铲]]></entry>
    <entry id="str_inventory_title_supplyholy_water"><![CDATA[官方圣水]]></entry>
    <entry id="str_inventory_title_gememerald"><![CDATA[官方绿宝石]]></entry>
    <entry id="dungeon_name_crypts"><![CDATA[官方遗迹]]></entry>
  </language>
</root>"#,
    );

    assert_eq!(loc.hero_class_name("crusader"), "官方十字军");
    assert_eq!(loc.hero_class_name("vestal"), "修女");
    assert_eq!(loc.hero_class_name("custom_mod_class"), "custom_mod_class");

    let exp = build_demo_with_locale(&loc);
    assert_eq!(exp.dungeon.name, "官方遗迹");
    assert_eq!(exp.party[0].class_name, "官方十字军");
    assert_eq!(exp.supplies["shovel"].name, "官方铁铲");
    assert!(exp.loot.iter().any(|l| l.id == "emerald" && l.name == "官方绿宝石"));

    let fountain = exp.map.areas["rm_c"].tiles[0].curio.as_ref().unwrap();
    assert_eq!(fountain.name, "官方圣泉");
    assert_eq!(fountain.interactions[1].supply_name.as_deref(), Some("官方圣水"));
    assert!(exp.alerts.iter().any(|a| a.detail.contains("官方铁铲短缺")));
}

#[test]
fn encounter_db_resolves_base_dlc_named_and_boss_encounters() {
    let mut loc = Locale::fallback_only();
    loc.load_xml_str(
        r#"<root><language id="schinese">
            <entry id="str_monstername_fungal_bloat_B"><![CDATA[真菌撕扯者]]></entry>
            <entry id="str_monstername_fungal_artillery_B"><![CDATA[真菌炮台]]></entry>
            <entry id="str_monstername_crone_B"><![CDATA[老巫妪]]></entry>
            <entry id="str_monstername_spider_webber_B"><![CDATA[巨型结网蛛]]></entry>
            <entry id="str_monstername_spider_spitter_B"><![CDATA[巨型喷毒蛛]]></entry>
            <entry id="str_monstername_sycophant_B"><![CDATA[谄媚者]]></entry>
            <entry id="str_monstername_tick_zombie_B"><![CDATA[祈求者]]></entry>
            <entry id="str_monstername_castellan_B"><![CDATA[城主]]></entry>
            <entry id="str_monstername_cauldron_empty_B"><![CDATA[大锅]]></entry>
            <entry id="str_monstername_hag_B"><![CDATA[女巫]]></entry>
            <entry id="str_monstername_carrion_eater_big_A"><![CDATA[大型食腐虫]]></entry>
        </language></root>"#,
    );

    let mut db = EncounterDb::empty();
    db.load_table_str(
        "weald",
        3,
        r#"
hall: .chance 2 .types spider_webber_B spider_webber_B spider_spitter_B
room: .chance 1 .types fungal_bloat_B fungal_bloat_B fungal_artillery_B crone_B
boss: .chance 1 .types cauldron_empty_B hag_B
"#,
    );
    db.merge_named_str(
        "weald",
        3,
        r#"
hall: .chance 0.5 .types sycophant_B
named: .name infested_egg_cluster_1 .chance 1 .types tick_zombie_B sycophant_B castellan_B
"#,
    );

    let hall = db
        .resolve_tile_encounter(
            "weald",
            3,
            AreaKind::Corridor,
            TileContent::Battle,
            Some(0),
            Some(0),
            None,
            &[],
            &loc,
        )
        .unwrap();
    assert_eq!(hall.summary(), "巨型结网蛛 ×2、巨型喷毒蛛");

    let named = db
        .resolve_tile_encounter(
            "weald",
            3,
            AreaKind::Room,
            TileContent::Battle,
            Some(3),
            Some(0),
            Some("infested_egg_cluster_1"),
            &[],
            &loc,
        )
        .unwrap();
    assert_eq!(named.kind, EncounterKind::Named);
    assert_eq!(named.summary(), "祈求者、谄媚者、城主");

    let boss = db
        .resolve_tile_encounter(
            "weald",
            3,
            AreaKind::Room,
            TileContent::BossBattle,
            Some(7),
            Some(-1),
            None,
            &["kill_hag_B".into()],
            &loc,
        )
        .unwrap();
    assert_eq!(boss.summary(), "大锅、女巫");
    assert_eq!(loc.monster_name("carrion_eater_large_A"), "大型食腐虫");
}

#[test]
fn decode_expedition_returns_not_in_expedition_when_map_missing() {
    let empty_dir = Path::new("/tmp");
    let err = dd_map_peeker::expedition::decode::decode_expedition(empty_dir, &GameData::offline());
    assert!(matches!(err, Err(dd_map_peeker::error::Error::NotInExpedition(_))));
}

struct DemoMetrics {
    rooms: usize,
    hazards: usize,
    curios: usize,
}

async fn check_demo_plan(app: axum::Router, mode: PlanMode) -> DemoMetrics {
    let exp = build_demo(&GameData::offline());
    let wire_mode = match mode {
        PlanMode::Fastest => "fastest",
        PlanMode::Safe => "safe",
        PlanMode::Bounty => "bounty",
    };
    let uri = format!("/api/plan?mode={wire_mode}");
    let response = app
        .oneshot(Request::get(uri).body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let body = axum::body::to_bytes(response.into_body(), 128 * 1024)
        .await
        .unwrap();

    let plan = mode.plan(&exp).unwrap();
    assert_eq!(body.as_ref(), serde_json::to_vec(&plan).unwrap(), "{mode:?}");

    let graph = exp.map.tile_graph();
    assert_eq!(graph.tiles.len(), 89);
    let path: Vec<_> = plan
        .path
        .iter()
        .map(|pos| graph.node_at(pos).unwrap())
        .collect();
    assert_eq!(plan.path[0], TilePos::new("rm_b", 0));
    for pair in path.windows(2) {
        assert!(graph.adj[pair[0]].contains(&pair[1]), "invalid edge {pair:?}");
    }

    let mut rooms = 0;
    let mut battles = 0;
    let mut traps = 0;
    let mut obstacles = 0;
    let mut first_visit = BTreeMap::new();
    for (step, &i) in path.iter().enumerate() {
        if first_visit.contains_key(&i) {
            continue;
        }
        first_visit.insert(i, step);
        let (area, _, n) = graph.tiles[i];
        rooms += usize::from(area.kind == AreaKind::Room);
        if step != 0 {
            battles += usize::from(n.content.has_battle());
            traps += usize::from(n.content == TileContent::Trap && !n.knowledge.is_revealed());
            obstacles += usize::from(n.content == TileContent::Obstacle);
        }
    }
    assert_eq!((traps, obstacles), (0, 1), "{mode:?}");

    let mut objectives = BTreeSet::new();
    let mut curios = BTreeSet::new();
    let mut keys = BTreeSet::new();
    let mut remaining = exp.supplies;
    for action in &plan.actions {
        match action {
            TileAction::Objective { pos } => {
                assert!(objectives.insert((pos.area.as_str(), pos.tile)));
            }
            TileAction::Curio { pos, supply } => {
                let i = graph.node_at(pos).unwrap();
                assert!(curios.insert(i));
                let curio = graph.tiles[i].2.curio.as_ref().unwrap();
                let def = curio_by_id(curio.id.as_deref().unwrap()).unwrap();
                let row = def
                    .interactions
                    .iter()
                    .find(|r| r.trigger_label.is_none() && r.supply_id == supply.as_deref())
                    .unwrap();
                for outcome in row.outcomes {
                    assert_ne!(outcome.tone, OutcomeTone::Negative);
                }
                if let Some(id) = supply {
                    let stock = remaining.get_mut(id).expect("carried supply");
                    assert!(stock.amount > 0);
                    stock.amount -= 1;
                    if id == "skeleton_key" {
                        keys.insert((pos.area.as_str(), pos.tile));
                    }
                }
            }
        }
    }
    assert_eq!(
        objectives,
        BTreeSet::from([("rm_d", 0), ("rm_g", 0), ("cr_e", 4)])
    );

    let actual = (path.len() - 1, rooms, battles, curios.len());
    match mode {
        PlanMode::Fastest => {
            assert_eq!(actual, (39, 5, 4, 4));
            assert!(keys.is_empty());
        }
        PlanMode::Safe => {
            assert_eq!(actual, (67, 7, 4, 7));
            assert_eq!(keys, BTreeSet::from([("cr_j", 3), ("sec0", 0)]));
        }
        PlanMode::Bounty => {
            assert_eq!(actual, (67, 8, 5, 8));
            assert_eq!(keys, BTreeSet::from([("rm_e", 0), ("cr_j", 3)]));
        }
    }

    DemoMetrics {
        rooms,
        hazards: battles + traps,
        curios: curios.len(),
    }
}

#[tokio::test]
async fn demo_plans_match_http_and_cache_across_requests() {
    let session = Session::new(None, true, Duration::from_secs(1), GameData::offline());
    let app = build_router(session);

    let fastest = check_demo_plan(app.clone(), PlanMode::Fastest).await;
    let safe = check_demo_plan(app.clone(), PlanMode::Safe).await;
    let bounty = check_demo_plan(app.clone(), PlanMode::Bounty).await;
    // Second request hits the `(seq, PlanMode)` cache seamlessly.
    let bounty_cached = check_demo_plan(app, PlanMode::Bounty).await;

    assert_eq!(bounty.curios, bounty_cached.curios);
    assert!(fastest.rooms < safe.rooms && safe.rooms < bounty.rooms);
    assert_eq!(fastest.hazards, safe.hazards);
    assert!(safe.hazards < bounty.hazards);
    assert!(fastest.curios < safe.curios && safe.curios < bounty.curios);
}
