use std::time::Duration;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use tower::ServiceExt;

use dd_map_peeker::dson::dd_hash_i32;
use dd_map_peeker::game::assets::AssetResolver;
use dd_map_peeker::game::demo::{build_demo_expedition, build_demo_expedition_with_loc};
use dd_map_peeker::game::localization::GameLocalization;
use dd_map_peeker::game::model::TileContent;
use dd_map_peeker::game::pathfinder::compute_route;
use dd_map_peeker::game::planner::{PlanMode, compute_auto_plan};
use dd_map_peeker::web::build_router;
use dd_map_peeker::web::state::WebAppState;

#[test]
fn demo_expedition_stats_and_alerts_are_consistent() {
    let snap = build_demo_expedition();

    assert_eq!(snap.stats.total_rooms, 10);
    assert_eq!(snap.stats.visited_rooms, 2);
    assert_eq!(snap.stats.obstacles, 3);
    assert_eq!(snap.stats.traps, 3);
    assert_eq!(snap.stats.hunger_checks, 2);
    assert_eq!(snap.stats.quest_objectives.len(), 3);
    assert_eq!(snap.stats.secret_locations.len(), 2); // sec0 + cr_i entrance
    assert_eq!(snap.stats.danger_curios.len(), 1); // Shambler's Altar

    // Demo has 3 obstacles and 2 shovels -> should trigger shovel deficit alert!
    assert!(
        snap.alerts
            .iter()
            .any(|a| a.message.contains("铁铲短缺")),
        "expected shovel deficit warning in demo alerts: {:?}",
        snap.alerts
    );
}

#[test]
fn pathfinder_routes_through_corridors_and_secret_door() {
    let snap = build_demo_expedition();

    // Shortest route from rm_b to sec0 should go rm_b -> cr_b -> rm_c -> cr_i -> sec0
    let route = compute_route(&snap.map, "rm_b", "sec0").expect("route to secret room exists");
    assert_eq!(route.areas, vec!["rm_b", "cr_b", "rm_c", "cr_i", "sec0"]);
    assert_eq!(route.rooms_crossed, 2); // rm_c + sec0
    assert_eq!(route.corridor_tiles, 12); // cr_b (6) + cr_i (6)
    assert_eq!(route.battles, 2); // cr_b battle + rm_c battle
    assert_eq!(route.traps, 1); // cr_b trap
    assert_eq!(route.hunger_checks, 1); // cr_i hunger check
    assert!(!route.highlighted_coords.is_empty());
}

#[test]
fn asset_resolver_provides_safe_fallbacks_and_blocks_traversal() {
    let resolver = AssetResolver::discover(None);

    let room = resolver.map_icon("room_battle").expect("room_battle asset");
    assert!(!room.bytes.is_empty());

    let supply = resolver.supply_icon("shovel").expect("shovel supply asset");
    assert!(!supply.bytes.is_empty());

    let hero = resolver
        .hero_portrait("crusader", 0)
        .expect("crusader hero portrait");
    assert!(!hero.bytes.is_empty());

    // Path traversal / unknown names must be rejected cleanly
    assert!(resolver.map_icon("../Cargo.toml").is_none());
    assert!(resolver.supply_icon("../../etc/passwd").is_none());
    assert!(resolver.hero_portrait("../secret", 0).is_none());
}

#[tokio::test]
async fn web_router_serves_frontend_api_route_and_assets() {
    let assets = AssetResolver::discover(None);
    let state = WebAppState::new(None, true, Duration::from_secs(1), assets);
    let app = build_router(state);

    // 1. Index HTML
    let resp = app
        .clone()
        .oneshot(Request::builder().uri("/").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);

    // 2. State JSON API
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/state")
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
    assert_eq!(json["state"]["status"], "active");
    assert_eq!(json["state"]["snapshot"]["dungeon_id"], "crypts");

    // 3. Route planning API
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/route?to=sec0")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let body = axum::body::to_bytes(resp.into_body(), 1024 * 1024)
        .await
        .unwrap();
    let route: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(route["to_area"], "sec0");

    // 4. Optimal auto-route planning APIs
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/plan?mode=fastest_quest")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let body = axum::body::to_bytes(resp.into_body(), 1024 * 1024)
        .await
        .unwrap();
    let plan: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(plan["mode"], "fastest_quest");
    assert_eq!(plan["waypoints"].as_array().unwrap().len(), 3);

    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/plan?mode=safe_max_profit")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let body = axum::body::to_bytes(resp.into_body(), 1024 * 1024)
        .await
        .unwrap();
    let plan: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(plan["mode"], "safe_max_profit");
    assert_eq!(plan["battles"], 0);
    assert!(plan["turnaround_count"].as_u64().unwrap() >= 1);

    // 5. Map sprite endpoint
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/assets/map/indicator")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);

    // 6. Reject path traversal on assets
    let resp = app
        .oneshot(
            Request::builder()
                .uri("/assets/supply/..%2F..%2Fetc%2Fpasswd")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::NOT_FOUND);
}

#[test]
fn planner_fastest_quest_gather_and_mid_corridor_backtrack() {
    let mut snap = build_demo_expedition();

    // Starting at rm_b: must gather all 3 holy_relics (cr_e[4], rm_g, rm_d)
    let plan = compute_auto_plan(&snap, PlanMode::FastestQuest).expect("fastest quest plan");
    assert!(plan.feasible);
    assert!(!plan.completed);
    assert_eq!(plan.waypoints.len(), 3);
    assert!(plan.total_steps > 0);

    // Starting at rm_f: optimal fastest route dips into cr_e[5->4] for holy_relic,
    // BACKTRACKS mid-corridor to rm_f (skipping cr_e[2] battle & rm_e battle!),
    // then proceeds rm_f -> rm_g -> rm_d with only 2 mandatory battles!
    snap.in_area = "rm_f".into();
    snap.in_tile_index = Some(0);
    let plan_f = compute_auto_plan(&snap, PlanMode::FastestQuest).expect("fastest quest from rm_f");
    assert_eq!(plan_f.waypoints.len(), 3);
    assert_eq!(
        plan_f.battles, 2,
        "backtracking out of cr_e avoids cr_e[2] and rm_e battles: {:?}",
        plan_f
    );
    assert!(plan_f.turnaround_count >= 1, "expected mid-corridor turnaround");
    assert!(plan_f.backtrack_steps > 0, "expected backtrack steps");
    let cr_e_wp = plan_f
        .waypoints
        .iter()
        .find(|w| w.area_id == "cr_e")
        .expect("cr_e quest waypoint");
    assert!(cr_e_wp.will_backtrack_after);
    assert_eq!(cr_e_wp.return_room_id.as_deref(), Some("rm_f"));
    // Verify we never stepped onto cr_e tile 2 (the battle tile)
    assert!(
        !plan_f
            .steps
            .iter()
            .any(|s| s.area_id == "cr_e" && s.tile_index == 2),
        "must not walk through cr_e[2] battle when backtracking from cr_e[4]"
    );
}

#[test]
fn planner_fastest_quest_explore_and_cleanse_and_boss() {
    // Explore 90%: 10 rooms, 2 visited -> needs 7 more rooms (may skip 1 costly room!)
    let mut snap = build_demo_expedition();
    snap.quest_type = "explore".into();
    snap.quest_type_name = "探索 90% 房间".into();
    let plan = compute_auto_plan(&snap, PlanMode::FastestQuest).expect("explore plan");
    assert!(plan.feasible);
    assert!(!plan.completed);
    assert!(
        plan.waypoints.len() >= 7 && plan.waypoints.len() <= 8,
        "explore 90% of 10 rooms (2 visited) needs 7 rooms, got {}",
        plan.waypoints.len()
    );
    assert!(
        !plan.waypoints.iter().any(|w| w.area_id == "sec0"),
        "secret rooms do not count toward explore 90%"
    );

    // Cleanse: must visit all 6 rooms with battles (rm_c, rm_d, rm_e, rm_g, rm_h, rm_j)
    snap.quest_type = "cleanse".into();
    let cleanse_plan = compute_auto_plan(&snap, PlanMode::FastestQuest).expect("cleanse plan");
    assert_eq!(cleanse_plan.waypoints.len(), 6);

    // Kill Boss: set rm_g to BossBattle and verify direct boss path
    snap.quest_type = "kill_boss".into();
    snap.map.areas.get_mut("rm_g").unwrap().tiles[0].content = TileContent::BossBattle;
    let boss_plan = compute_auto_plan(&snap, PlanMode::FastestQuest).expect("boss plan");
    assert_eq!(boss_plan.waypoints.len(), 1);
    assert_eq!(boss_plan.waypoints[0].area_id, "rm_g");
}

#[test]
fn planner_safe_max_profit_avoids_all_battles_and_backtracks_mid_corridor() {
    let mut snap = build_demo_expedition();

    // From rm_b: should collect safe reachable curios (iron_maiden w/ herbs, suit_of_armor, sconce)
    // using mid-corridor backtracking, with STRICTLY 0 battles!
    let plan = compute_auto_plan(&snap, PlanMode::SafeMaxProfit).expect("safe profit plan");
    assert!(plan.feasible);
    assert_eq!(plan.battles, 0, "SafeMaxProfit must NEVER enter a battle tile");
    assert!(plan.estimated_profit >= 200);
    assert!(plan.net_score > 0);
    assert!(plan.turnaround_count >= 1);
    assert!(plan.backtrack_steps > 0);
    assert!(
        plan.waypoints.iter().any(|w| w.area_id == "cr_h" && w.tile_index == 2),
        "should collect iron_maiden in cr_h[2] with medicinal_herbs and backtrack before cr_h[4] battle"
    );

    // Verify supply-awareness: removing medicinal_herbs makes iron_maiden unsafe bare-handed -> skipped!
    snap.supplies.remove("medicinal_herbs");
    let plan_no_herbs =
        compute_auto_plan(&snap, PlanMode::SafeMaxProfit).expect("safe profit without herbs");
    assert_eq!(plan_no_herbs.battles, 0);
    assert!(
        !plan_no_herbs
            .waypoints
            .iter()
            .any(|w| w.area_id == "cr_h" && w.tile_index == 2),
        "must skip iron_maiden without medicinal_herbs"
    );

    // From rm_i: should enter cr_i from rm_i, loot Secret Room sec0 (+1000 w/ skeleton_key!),
    // backtrack mid-corridor to rm_i (avoiding cr_i[1] HungerCheck & rm_c Battle!),
    // and loot locked_sarcophagus in cr_j[3] without touching rm_h Battle!
    let mut snap_i = build_demo_expedition();
    snap_i.in_area = "rm_i".into();
    snap_i.in_tile_index = Some(0);
    let plan_i = compute_auto_plan(&snap_i, PlanMode::SafeMaxProfit).expect("safe profit from rm_i");
    assert_eq!(plan_i.battles, 0);
    assert_eq!(
        plan_i.hunger_checks, 0,
        "entering cr_i from rm_i and backtracking from sec0 avoids cr_i[1] hunger check"
    );
    assert!(
        plan_i.waypoints.iter().any(|w| w.area_id == "sec0"),
        "must loot secret room sec0"
    );
    assert!(
        plan_i.waypoints.iter().any(|w| w.area_id == "cr_j" && w.tile_index == 3),
        "must loot locked_sarcophagus in cr_j[3]"
    );
    assert!(plan_i.estimated_profit >= 1300);

    // Starting mid-corridor in cr_h[1]: can move to cr_h[2] (iron_maiden) and backtrack to rm_b
    let mut snap_mid = build_demo_expedition();
    snap_mid.in_area = "cr_h".into();
    snap_mid.in_tile_index = Some(1);
    let plan_mid =
        compute_auto_plan(&snap_mid, PlanMode::SafeMaxProfit).expect("safe profit mid-corridor");
    assert_eq!(plan_mid.battles, 0);
    assert_eq!(plan_mid.start_area, "cr_h");
    assert_eq!(plan_mid.start_tile_index, 1);
    assert!(plan_mid.waypoints.iter().any(|w| w.area_id == "cr_h" && w.tile_index == 2));
}

#[test]
fn localization_enforces_three_tier_priority_and_preserves_tactics() {
    let mut loc = GameLocalization::fallback_only();
    let sample_xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<root>
  <language id="schinese">
    <entry id="hero_class_name_crusader"><![CDATA[官方十字军]]></entry>
    <entry id="str_curio_title_holy_fountain"><![CDATA[官方圣泉]]></entry>
    <entry id="str_curio_content_holy_fountain"><![CDATA[以神圣意图装饰的喷泉]]></entry>
    <entry id="str_curio_title_cosmic_spiderweb"><![CDATA[诡异的蛛网]]></entry>
    <entry id="str_curio_title_custom_xml_curio"><![CDATA[仅存在于XML的新奇物]]></entry>
    <entry id="str_curio_content_custom_xml_curio"><![CDATA[官方描述文本]]></entry>
    <entry id="str_inventory_title_supplyshovel"><![CDATA[官方铁铲]]></entry>
    <entry id="str_inventory_title_supplyholy_water"><![CDATA[官方圣水]]></entry>
    <entry id="str_inventory_title_gememerald"><![CDATA[官方绿宝石]]></entry>
    <entry id="str_monstername_necromancer_A"><![CDATA[死灵法师学徒]]></entry>
    <entry id="dungeon_name_crypts"><![CDATA[官方遗迹]]></entry>
    <entry id="town_quest_difficulty_3"><![CDATA[精英（3级）]]></entry>
    <entry id="town_quest_length_2"><![CDATA[中型]]></entry>
  </language>
</root>"#;
    loc.load_xml_str(sample_xml);

    // 1. Tier 1: Official XML overrides built-in fallback
    assert_eq!(loc.hero_class_name("crusader"), "官方十字军");
    assert_eq!(loc.curio_name("holy_fountain"), "官方圣泉");
    assert_eq!(
        loc.curio_description("holy_fountain").as_deref(),
        Some("以神圣意图装饰的喷泉")
    );
    assert_eq!(loc.supply_name("shovel"), "官方铁铲");
    assert_eq!(loc.loot_name("gem", "emerald"), "官方绿宝石");
    assert_eq!(loc.monster_name("necromancer"), "死灵法师学徒");
    assert_eq!(loc.dungeon_name("crypts"), "官方遗迹");

    // Official XML curio hashes resolve even if absent from tactical catalog
    let xml_only_hash = dd_hash_i32("custom_xml_curio");
    assert_eq!(loc.curio_id_from_hash(xml_only_hash), Some("custom_xml_curio"));
    assert_eq!(loc.curio_name("custom_xml_curio"), "仅存在于XML的新奇物");
    assert_eq!(
        loc.curio_description("custom_xml_curio").as_deref(),
        Some("官方描述文本")
    );

    // Canonical game curio hash for Weald eerie spiderweb (`cosmic_spiderweb` = -2101263498)
    assert_eq!(dd_hash_i32("cosmic_spiderweb"), -2_101_263_498);
    assert_eq!(loc.curio_id_from_hash(-2_101_263_498), Some("cosmic_spiderweb"));
    assert_eq!(loc.curio_name("eerie_spiderweb"), "诡异的蛛网");

    // 2. Tier 2: Built-in Chinese fallback when absent from XML (e.g. instant-loot curios)
    assert_eq!(loc.hero_class_name("vestal"), "修女");
    assert_eq!(loc.curio_name("crate"), "木箱");
    assert_eq!(loc.supply_name("torch"), "火把");
    assert_eq!(loc.loot_name("heirloom", "bust"), "雕像");
    assert_eq!(loc.dungeon_name("weald"), "荒野");

    // 3. Tier 3: Raw English ID as final fallback
    assert_eq!(loc.hero_class_name("custom_mod_class"), "custom_mod_class");
    assert_eq!(loc.curio_name("custom_mod_curio"), "custom_mod_curio");
    assert_eq!(loc.supply_name("custom_mod_supply"), "custom_mod_supply");
    assert_eq!(loc.loot_name("trinket", "mod_trinket_x"), "mod_trinket_x");
    assert_eq!(loc.monster_name("custom_mod_boss"), "custom_mod_boss");
    assert_eq!(loc.dungeon_name("custom_mod_dungeon"), "custom_mod_dungeon");

    // Demo expedition uses official localization AND preserves project tactical tips
    let snap = build_demo_expedition_with_loc(&loc);
    assert_eq!(snap.dungeon_name, "官方遗迹");
    assert_eq!(snap.party[0].class_zh, "官方十字军");
    assert_eq!(snap.supplies["shovel"].name_zh, "官方铁铲");
    assert!(
        snap.extra_loot
            .iter()
            .any(|l| l.id == "emerald" && l.name_zh == "官方绿宝石")
    );
    let fountain = snap.map.areas["rm_c"].tiles[0]
        .curio
        .as_ref()
        .expect("holy_fountain in rm_c");
    assert_eq!(fountain.name, "官方圣泉");
    assert_eq!(
        fountain.description.as_deref(),
        Some("以神圣意图装饰的喷泉")
    );
    assert_eq!(
        fountain.recommended_supply_name.as_deref(),
        Some("官方圣水")
    );
    assert!(
        fountain.tip.contains("回血"),
        "project-authored tactical tip must be preserved: {}",
        fountain.tip
    );
    assert!(
        snap.alerts
            .iter()
            .any(|a| a.message.contains("官方铁铲短缺")),
        "tactical alerts should use localized supply names: {:?}",
        snap.alerts
    );
}
