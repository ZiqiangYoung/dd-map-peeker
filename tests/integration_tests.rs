use std::time::Duration;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use tower::ServiceExt;

use dd_map_peeker::dson::dd_hash_i32;
use dd_map_peeker::game::assets::AssetResolver;
use dd_map_peeker::game::catalog::{CURIO_DEFS, CurioRisk, OutcomeTone};
use dd_map_peeker::game::demo::{build_demo_expedition, build_demo_expedition_with_loc};
use dd_map_peeker::game::localization::GameLocalization;
use dd_map_peeker::game::mash::{MashCatalog, build_encounter_info};
use dd_map_peeker::game::model::{AreaKind, CurioInfo, ExpeditionSnapshot, Knowledge, TileContent};
use dd_map_peeker::game::pathfinder::{compute_route, compute_route_from_tile};
use dd_map_peeker::game::planner::{
    AutoRoutePlan, PlanMode, PlannedCurioAction, WaypointKind, compute_auto_plan,
};
use dd_map_peeker::web::build_router;
use dd_map_peeker::web::state::WebAppState;

#[test]
fn demo_battles_preserve_individual_enemy_ranks() {
    let snap = build_demo_expedition();
    let ranks = |area: &str, tile: usize| {
        let enc = snap.map.areas[area].tiles[tile].encounter.as_ref().unwrap();
        enc.formation
            .iter()
            .map(|e| (e.sprite_id.as_str(), e.rank_start, e.rank_end, e.size))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        ranks("rm_g", 0),
        [
            ("gargoyle", 1, 1, 1),
            ("ghoul", 2, 3, 2),
            ("gargoyle", 4, 4, 1)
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
fn demo_expedition_stats_and_alerts_are_consistent() {
    let snap = build_demo_expedition();

    assert_eq!(snap.stats.total_rooms, 10);
    assert_eq!(snap.stats.visited_rooms, 2);
    assert_eq!(snap.stats.obstacles, 3);
    assert_eq!(snap.stats.traps, 3);
    assert_eq!(snap.stats.hunger_checks, 2);
    assert_eq!(snap.stats.quest_objectives.len(), 3);
    assert_eq!(snap.stats.secret_locations.len(), 2); // sec0 + cr_i entrance
    assert!(snap.stats.secret_locations.iter().any(|location| {
        location.area_id == "sec0" && location.summary == "隐藏房 sec0 · 古老的神器"
    }));
    assert_eq!(snap.stats.danger_curios.len(), 1); // Shambler's Altar
    assert_eq!(
        snap.stats.battles_list.len(),
        snap.stats.room_battles + snap.stats.corridor_battles
    );
    assert_eq!(snap.stats.battles_list.len(), 10);

    // Every battle tile in demo should carry a localized encounter lineup
    for area in snap.map.areas.values() {
        for tile in &area.tiles {
            if tile.content.has_battle() {
                let enc = tile
                    .encounter
                    .as_ref()
                    .expect("battle tile must have encounter");
                assert!(!enc.enemies.is_empty());
                assert!(!enc.summary.is_empty());
                assert!(enc.formation.iter().map(|e| &e.id).eq(&enc.monster_ids));
            } else {
                assert!(tile.encounter.is_none());
            }
        }
    }

    // Demo has 3 obstacles and 2 shovels -> should trigger shovel deficit alert with exact corridor tile target!
    let shovel_alert = snap
        .alerts
        .iter()
        .find(|a| a.message.contains("铁铲短缺"))
        .expect("expected shovel deficit warning in demo alerts");
    assert_eq!(shovel_alert.target_area.as_deref(), Some("cr_c"));
    assert_eq!(shovel_alert.target_tile_key.as_deref(), Some("tile2"));
    assert!(
        shovel_alert
            .short_message
            .as_deref()
            .is_some_and(|s| s.contains("2/3"))
    );

    // Secret room alert targets the corridor secret entrance tile (`cr_i` `tile3`) rather than tile0 doorway
    let secret_alert = snap
        .alerts
        .iter()
        .find(|a| a.message.contains("隐藏房间"))
        .expect("expected secret room alert");
    assert_eq!(secret_alert.target_area.as_deref(), Some("cr_i"));
    assert_eq!(secret_alert.target_tile_key.as_deref(), Some("tile3"));

    // Party max_hp is populated accurately per class so low-HP heroes don't look half-dead
    assert_eq!(snap.party[0].max_hp, Some(47.0));
    assert_eq!(snap.party[2].max_hp, Some(30.0));
}

#[test]
fn pathfinder_routes_through_corridors_and_secret_door() {
    let snap = build_demo_expedition();

    // Shortest route from rm_b to sec0 should go rm_b -> cr_b -> rm_c -> cr_i[0..=3] -> sec0
    let route = compute_route(&snap.map, "rm_b", "sec0").expect("route to secret room exists");
    assert_eq!(route.areas, vec!["rm_b", "cr_b", "rm_c", "cr_i", "sec0"]);
    assert_eq!(route.rooms_crossed, 2); // rm_c + sec0
    assert_eq!(route.corridor_tiles, 10); // cr_b (6) + cr_i[0..=3] (4, enters sec0 at tile3)
    assert_eq!(route.tiles.len(), 13); // start tile + 10 corridor tiles + 2 rooms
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
    let body = axum::body::to_bytes(resp.into_body(), 128 * 1024)
        .await
        .unwrap();
    let html = std::str::from_utf8(&body).unwrap();
    let nosleep = "/static/NoSleep.min.js";
    assert!(html.find(nosleep).unwrap() < html.find("/static/app.js").unwrap());
    assert!(html.contains("/static/monsters.js"));
    assert!(html.contains("id=\"btnFollowParty\""));
    assert!(html.contains("id=\"followPartyStatus\""));
    assert!(html.contains("id=\"btnKeepAwake\""));
    assert!(html.contains("id=\"planSupplies\""));
    assert!(html.contains(r#"<span class="plan-opt-badge">最小战损</span>"#));
    assert!(html.contains("/static/style.css"));

    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/static/app.js")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let body = axum::body::to_bytes(resp.into_body(), 256 * 1024)
        .await
        .unwrap();
    let js = std::str::from_utf8(&body).unwrap();
    assert!(js.contains("dd_map_peeker_follow_party_v1"));
    assert!(js.contains("getVisibleViewportRect"));
    assert!(js.contains("plan.unscouted_traps"));
    assert!(
        js.contains(r#"plan.extra_battles === 0 ? "mandatory" : isBounty ? "bounty" : "danger""#)
    );
    for mode in PLAN_MODES {
        let tagline = mode.tagline_zh();
        assert!(html.contains(tagline), "missing {mode:?} description in /");
        assert!(js.contains(tagline), "missing {mode:?} tagline in app.js");
    }
    assert!(js.contains("isBossTile"));
    assert!(js.contains("planned_curio_action") && js.contains("plan-highlighted"));
    for marker in [
        "enc.formation",
        "rank_start",
        "rank_end",
        "enemy.sprite_id",
        "/assets/monster/${encodeURIComponent(spriteId)}",
        "grid-column: span ${size}",
        "formation-grid",
        "formation-empty",
        "encounter-target",
    ] {
        assert!(js.contains(marker), "missing formation markup: {marker}");
    }
    for removed in ["curio.tip", "c.tip", "recommended_supply", "alt_supply"] {
        assert!(!js.contains(removed), "stale curio field: {removed}");
    }

    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/static/style.css")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let body = axum::body::to_bytes(resp.into_body(), 128 * 1024)
        .await
        .unwrap();
    let css = std::str::from_utf8(&body).unwrap();
    assert!(css.contains(".route-pill.mandatory"));
    assert!(css.split('}').any(|rule| {
        rule.contains(".formation-grid {")
            && rule.contains("grid-template-columns: repeat(4, minmax(0, 1fr))")
    }));
    assert!(
        css.contains(".follow-party-control") && css.contains("#followPartyStatus:not(:empty)")
    );
    assert!(css.contains(".formation-sprite") && css.contains(".formation-empty"));
    assert!(css.contains(".encounter-card .formation-grid"));
    assert!(css.contains(".encounter-target .formation-grid"));

    let resp = app
        .clone()
        .oneshot(Request::builder().uri(nosleep).body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    assert!(
        resp.headers()["content-type"]
            .to_str()
            .unwrap()
            .starts_with("application/javascript")
    );
    let body = axum::body::to_bytes(resp.into_body(), 128 * 1024)
        .await
        .unwrap();
    assert_eq!(&body[..], include_bytes!("../web/vendor/NoSleep.min.js"));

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
    let snapshot = &json["state"]["snapshot"];
    assert_eq!(snapshot["hunger_room_buffer"], 0);
    assert_eq!(snapshot["retreat_room"], "rm_b");
    assert_eq!(snapshot["stats"]["hunger_checks"], 2);
    assert_eq!(snapshot["stats"]["buffered_hunger_checks"], 0);
    let tiles = &snapshot["map"]["areas"]["cr_i"]["tiles"];
    assert_eq!(
        tiles[1]["hunger_risk"],
        serde_json::json!({
            "status": "active",
            "min_rooms_to_reach": 1,
            "buffer_on_arrival": -1
        })
    );
    assert!(tiles[0].get("hunger_risk").is_none());
    assert_eq!(
        json["state"]["snapshot"]["stats"]["battles_list"]
            .as_array()
            .unwrap()
            .len(),
        10
    );
    assert!(
        json["state"]["snapshot"]["map"]["areas"]["rm_c"]["tiles"][0]["encounter"]["summary"]
            .as_str()
            .is_some_and(|s| !s.is_empty())
    );

    let encounter = &json["state"]["snapshot"]["map"]["areas"]["rm_g"]["tiles"][0]["encounter"];
    assert_eq!(encounter["enemies"][0]["count"], 2);
    assert_eq!(
        encounter["formation"][1],
        serde_json::json!({
            "id": "ghoul_B",
            "sprite_id": "ghoul",
            "name": encounter["enemies"][1]["name"],
            "rank_start": 2,
            "rank_end": 3,
            "size": 2,
        })
    );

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
    assert_eq!(route["hunger_checks"], 1);
    assert_eq!(route["buffered_hunger_passes"], 0);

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
    assert_eq!(plan["hunger_checks"], 0);
    assert_eq!(plan["buffered_hunger_passes"], 0);
    assert_eq!(plan["mode_name"], "速通撤离");
    assert_eq!(plan["mode_tagline"], PlanMode::FastestQuest.tagline_zh());
    assert_eq!(plan["unscouted_traps"], 0);
    assert_eq!(plan["extra_battles"], 0);
    let stops = plan["waypoints"].as_array().unwrap();
    assert_eq!(stops.iter().filter(|wp| wp["kind"] == "quest").count(), 3);
    assert_eq!(stops.len(), 7);
    assert_eq!(stops[0]["area_id"], "cr_b");
    assert_eq!(
        stops[0]["planned_curio_action"],
        serde_json::json!({"type": "supply", "supply_id": "holy_water"})
    );
    assert_eq!(stops[5]["area_id"], "cr_m");
    assert_eq!(stops[5]["planned_curio_action"]["type"], "bare");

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
    assert!(plan["buffered_hunger_passes"].is_u64());
    assert_eq!(plan["mode_name"], "潜行搜刮");
    assert_eq!(plan["mode_tagline"], PlanMode::SafeMaxProfit.tagline_zh());
    assert_eq!(plan["battles"], 4);
    assert_eq!(plan["extra_battles"], 0);
    assert!(plan.get("estimated_profit").is_none());
    assert!(plan.get("net_score").is_none());
    assert!(!plan["summary"].as_str().unwrap().contains('$'));
    assert_eq!(
        plan["expected_loot"],
        serde_json::json!({"heirloom": 8.41, "wealth": 12.91})
    );
    assert!(plan["turnaround_count"].as_u64().unwrap() >= 1);
    let wp_areas: Vec<&str> = plan["waypoints"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|w| w["area_id"].as_str())
        .collect();
    assert!(wp_areas.contains(&"rm_c"));
    assert!(wp_areas.contains(&"sec0"));
    assert!(!wp_areas.contains(&"rm_e"));
    assert!(wp_areas.contains(&"rm_d"));
    assert!(wp_areas.contains(&"rm_g"));
    assert!(wp_areas.contains(&"cr_e"));

    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/plan?mode=bounty_raid")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let body = axum::body::to_bytes(resp.into_body(), 1024 * 1024)
        .await
        .unwrap();
    let bounty_plan: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(bounty_plan["mode"], "bounty_raid");
    assert!(bounty_plan["buffered_hunger_passes"].is_u64());
    assert_eq!(bounty_plan["mode_name"], "赏金攻坚");
    assert_eq!(
        bounty_plan["mode_tagline"],
        PlanMode::BountyRaid.tagline_zh()
    );
    assert!(bounty_plan.get("estimated_profit").is_none());
    assert!(
        bounty_plan["expected_loot"]["heirloom"].as_f64().unwrap()
            > plan["expected_loot"]["heirloom"].as_f64().unwrap()
    );

    // 5. Map sprite & atmospheric background endpoints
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

    let bg_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/assets/bg/crypts")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(bg_resp.status(), StatusCode::OK);

    for (id, expected) in [
        ("ghoul_B", StatusCode::OK),
        ("ghoul", StatusCode::OK),
        ("bad%20id", StatusCode::NOT_FOUND),
        ("..%2F..%2Fetc%2Fpasswd", StatusCode::NOT_FOUND),
    ] {
        let resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri(format!("/assets/monster/{id}"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), expected, "{id}");
        if expected == StatusCode::OK {
            assert!(matches!(
                resp.headers()["content-type"].to_str().unwrap(),
                "image/png" | "image/svg+xml; charset=utf-8"
            ));
        }
    }

    for (uri, expected) in [
        ("/static/monsters.js", StatusCode::OK),
        ("/assets/monster/..%2Fghoul/idle", StatusCode::NOT_FOUND),
        ("/assets/monster/bad%20id/idle", StatusCode::NOT_FOUND),
    ] {
        let resp = app
            .clone()
            .oneshot(Request::builder().uri(uri).body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(resp.status(), expected, "{uri}");
    }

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
    assert_eq!(plan.curios_collected, 4);
    assert_eq!(
        plan.waypoints.iter().map(|wp| wp.kind).collect::<Vec<_>>(),
        [
            WaypointKind::Curio,
            WaypointKind::Curio,
            WaypointKind::Quest,
            WaypointKind::Curio,
            WaypointKind::Quest,
            WaypointKind::Curio,
            WaypointKind::Quest,
        ]
    );
    assert_eq!(plan.expected_loot.heirloom, 3.0); // Crate on cr_m
    assert_eq!(plan.expected_loot.wealth, 6.8);
    assert!(plan.total_steps > 0);

    // Starting at rm_f: optimal fastest route dips into cr_e[5->4] for holy_relic,
    // BACKTRACKS mid-corridor to rm_f (skipping cr_e[2] battle & rm_e battle!),
    // then proceeds rm_f -> rm_g -> rm_d with only 2 mandatory battles!
    snap.in_area = "rm_f".into();
    snap.in_tile_index = Some(0);
    let plan_f = compute_auto_plan(&snap, PlanMode::FastestQuest).expect("fastest quest from rm_f");
    assert_eq!(plan_f.waypoints.len(), 4);
    assert_eq!(plan_f.curios_collected, 1);
    assert_eq!(
        plan_f.battles, 2,
        "backtracking out of cr_e avoids cr_e[2] and rm_e battles: {:?}",
        plan_f
    );
    assert!(
        plan_f.turnaround_count >= 1,
        "expected mid-corridor turnaround"
    );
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
    let explored = plan
        .waypoints
        .iter()
        .filter(|wp| wp.kind == WaypointKind::ExploreRoom)
        .count();
    assert!((7..=8).contains(&explored), "explored {explored} rooms");
    assert!(
        !plan.waypoints.iter().any(|w| w.area_id == "sec0"),
        "secret rooms do not count toward explore 90%"
    );

    // Cleanse: must visit all 6 rooms with battles (rm_c, rm_d, rm_e, rm_g, rm_h, rm_j)
    snap.quest_type = "cleanse".into();
    let cleanse_plan = compute_auto_plan(&snap, PlanMode::FastestQuest).expect("cleanse plan");
    assert_eq!(
        cleanse_plan
            .waypoints
            .iter()
            .filter(|wp| wp.kind == WaypointKind::CleanseBattle)
            .count(),
        6
    );
    let fountain = cleanse_plan
        .waypoints
        .iter()
        .find(|wp| wp.area_id == "rm_c")
        .unwrap();
    assert_eq!(
        fountain.planned_curio_action,
        Some(PlannedCurioAction::Bare)
    );
    assert_eq!(fountain.expected_loot.heirloom, 0.0);
    assert_eq!(fountain.expected_loot.wealth, 1.0);

    // Kill Boss: set rm_g to BossBattle and verify direct boss path
    snap.quest_type = "kill_boss".into();
    snap.map.areas.get_mut("rm_g").unwrap().tiles[0].content = TileContent::BossBattle;
    let boss_plan = compute_auto_plan(&snap, PlanMode::FastestQuest).expect("boss plan");
    let boss = boss_plan.waypoints.last().unwrap();
    assert_eq!(boss.kind, WaypointKind::Boss);
    assert_eq!(boss.area_id, "rm_g");
    assert_eq!(boss.step_index, boss_plan.total_steps);
}

#[test]
fn planner_safe_max_profit_completes_quest_with_min_battles_and_max_loot() {
    let snap = build_demo_expedition();

    // 1. Demo gather quest from rm_b:
    // Going through rm_e costs four battles plus the unscouted cr_f[2] trap.
    // Via rm_c we can double back from the relic and reach rm_g through rm_d.
    let plan = compute_auto_plan(&snap, PlanMode::SafeMaxProfit).expect("safe profit plan");
    assert!(plan.feasible);
    assert!(!plan.completed);
    assert_eq!(
        plan.battles, 4,
        "must fight only the minimum 4 mandatory battles, never extra battles: {:?}",
        plan
    );
    assert_eq!(plan.extra_battles, 0);
    assert_eq!((plan.traps, plan.unscouted_traps), (1, 0)); // Scouted cr_b[1].
    // Heirlooms from the iron maiden (2.21), sarcophagus (3.2) and crate (3).
    assert_eq!(plan.expected_loot.heirloom, 8.41);
    assert_eq!(plan.expected_loot.wealth, 12.91);
    let crate_wp = plan
        .waypoints
        .iter()
        .find(|wp| wp.area_id == "cr_m" && wp.tile_index == 3)
        .unwrap();
    assert_eq!(
        crate_wp.planned_curio_action,
        Some(PlannedCurioAction::Bare)
    );
    assert_eq!(crate_wp.expected_loot.heirloom, 3.0);
    assert_eq!(crate_wp.expected_loot.wealth, 0.0);
    assert!(plan.turnaround_count >= 1);
    assert!(plan.backtrack_steps > 0);
    // All 3 quest targets must be completed
    assert!(plan.waypoints.iter().any(|w| w.area_id == "rm_d"));
    assert!(plan.waypoints.iter().any(|w| w.area_id == "rm_g"));
    assert!(
        plan.waypoints
            .iter()
            .any(|w| w.area_id == "cr_e" && w.tile_index == 4)
    );
    assert!(plan.waypoints.iter().any(|w| w.area_id == "sec0"));
    assert!(
        plan.waypoints
            .iter()
            .any(|w| w.area_id == "cr_j" && w.tile_index == 3)
    );
    assert!(
        plan.waypoints
            .iter()
            .any(|w| w.area_id == "cr_h" && w.tile_index == 2)
    );
    assert!(plan.waypoints.iter().any(
        |wp| wp.area_id == "rm_c" && wp.planned_curio_action == Some(PlannedCurioAction::Bare)
    ));
    assert!(!plan.steps.iter().any(|s| s.area_id == "rm_e"));
    assert!(!plan.steps.iter().any(|s| s.area_id == "rm_h"));
    assert!(!plan.steps.iter().any(|s| s.area_id == "rm_j"));
    assert!(
        plan.steps
            .iter()
            .any(|s| s.area_id == "cr_b" && s.tile_index == 3)
    );
    assert!(
        !plan
            .steps
            .iter()
            .any(|s| s.area_id == "cr_h" && s.tile_index == 4)
    );
    // Route should finish on a quest target so player can immediately return to town
    let last_wp = plan.waypoints.last().expect("at least one waypoint");
    assert!(matches!(last_wp.area_id.as_str(), "rm_d" | "rm_g" | "cr_e"));

    // 2. Boss routes via rm_d (four fights) and rm_e (three fights and cr_f[2])
    // tie on risk. The keyed chest in rm_e wins on heirlooms.
    let mut boss_snap = build_demo_expedition();
    boss_snap.quest_type = "kill_boss".into();
    boss_snap.map.areas.get_mut("rm_g").unwrap().tiles[0].content = TileContent::BossBattle;
    let boss_plan =
        compute_auto_plan(&boss_snap, PlanMode::SafeMaxProfit).expect("boss safe profit plan");
    assert_eq!(boss_plan.battles, 3);
    assert_eq!(boss_plan.unscouted_traps, 1);
    assert_eq!(boss_plan.extra_battles, 0);
    assert_eq!(boss_plan.expected_loot.heirloom, 18.21);
    assert_eq!(boss_plan.expected_loot.wealth, 1.01);
    assert!(boss_plan.waypoints.iter().any(|w| w.area_id == "rm_e"
        && w.recommended_supply.as_deref() == Some("skeleton_key")));
    assert!(!boss_plan.waypoints.iter().any(|w| w.area_id == "sec0"));
    assert_eq!(
        boss_plan.waypoints.last().map(|w| w.area_id.as_str()),
        Some("rm_g"),
        "boss route should finish at the Boss room"
    );

    // 3. Quest already completed -> strictly 0-battle max-profit sweep before returning to town!
    let mut done_snap = build_demo_expedition();
    done_snap.map.areas.get_mut("rm_d").unwrap().tiles[0].curio = None;
    done_snap.map.areas.get_mut("rm_d").unwrap().tiles[0].content = TileContent::Battle;
    done_snap.map.areas.get_mut("rm_g").unwrap().tiles[0].curio = None;
    done_snap.map.areas.get_mut("rm_g").unwrap().tiles[0].content = TileContent::Battle;
    done_snap.map.areas.get_mut("cr_e").unwrap().tiles[4].curio = None;
    done_snap.map.areas.get_mut("cr_e").unwrap().tiles[4].content = TileContent::Empty;

    let done_plan =
        compute_auto_plan(&done_snap, PlanMode::SafeMaxProfit).expect("post-quest profit plan");
    assert!(done_plan.completed);
    assert_eq!(done_plan.battles, 0, "post-quest sweep must have 0 battles");
    // The iron maiden is the only pickup reachable without a battle.
    assert_eq!(done_plan.waypoints.len(), 1);
    assert_eq!(done_plan.turnaround_count, 0);
    let last = done_plan.steps.last().unwrap();
    assert_eq!((last.area_id.as_str(), last.tile_index), ("cr_h", 2));

    // Supply-awareness: removing medicinal_herbs makes iron_maiden unsafe bare-handed -> skipped!
    done_snap.supplies.remove("medicinal_herbs");
    let plan_no_herbs =
        compute_auto_plan(&done_snap, PlanMode::SafeMaxProfit).expect("safe profit without herbs");
    assert_eq!(plan_no_herbs.battles, 0);
    assert!(
        !plan_no_herbs
            .waypoints
            .iter()
            .any(|w| w.area_id == "cr_h" && w.tile_index == 2),
        "must skip iron_maiden without medicinal_herbs"
    );

    // Post-quest from rm_i: loot sec0 & cr_j[3] with 0 battles and 0 hunger checks!
    let mut done_i = done_snap.clone();
    done_i.in_area = "rm_i".into();
    done_i.in_tile_index = Some(0);
    let plan_i =
        compute_auto_plan(&done_i, PlanMode::SafeMaxProfit).expect("safe profit from rm_i");
    assert!(plan_i.completed);
    assert_eq!(plan_i.battles, 0);
    assert_eq!(plan_i.hunger_checks, 0);
    assert!(plan_i.waypoints.iter().any(|w| w.area_id == "sec0"));
    assert!(
        plan_i
            .waypoints
            .iter()
            .any(|w| w.area_id == "cr_j" && w.tile_index == 3)
    );
    assert!(plan_i.expected_loot.wealth >= 4.0 && plan_i.expected_loot.heirloom >= 1.0);

    // Starting mid-corridor in cr_h[1] (quest already done): stop at the iron maiden
    let mut done_mid = build_demo_expedition();
    done_mid.map.areas.get_mut("rm_d").unwrap().tiles[0].curio = None;
    done_mid.map.areas.get_mut("rm_d").unwrap().tiles[0].content = TileContent::Battle;
    done_mid.map.areas.get_mut("rm_g").unwrap().tiles[0].curio = None;
    done_mid.map.areas.get_mut("rm_g").unwrap().tiles[0].content = TileContent::Battle;
    done_mid.map.areas.get_mut("cr_e").unwrap().tiles[4].curio = None;
    done_mid.map.areas.get_mut("cr_e").unwrap().tiles[4].content = TileContent::Empty;
    done_mid.in_area = "cr_h".into();
    done_mid.in_tile_index = Some(1);
    let plan_mid =
        compute_auto_plan(&done_mid, PlanMode::SafeMaxProfit).expect("safe profit mid-corridor");
    assert_eq!(plan_mid.battles, 0);
    assert_eq!(plan_mid.start_area, "cr_h");
    assert_eq!(plan_mid.start_tile_index, 1);
    assert!(
        plan_mid
            .waypoints
            .iter()
            .any(|w| w.area_id == "cr_h" && w.tile_index == 2)
    );
}

#[test]
fn curio_catalog_has_factual_outcomes_and_complete_probabilities() {
    let loc = GameLocalization::fallback_only();
    let forbidden = [
        "务必",
        "建议",
        "极易",
        "勿用",
        "手贱",
        "极佳",
        "推荐",
        "不要点燃",
        "谨慎互动",
        "★",
        "⚠",
    ];
    for def in CURIO_DEFS {
        let id = def.id;
        assert_eq!(loc.curio_id_from_hash(dd_hash_i32(id)), Some(id));
        assert!(!def.interactions.is_empty(), "{id}");
        let info = CurioInfo::from_catalog(id, dd_hash_i32(id), &loc).unwrap();
        let serialized = serde_json::to_string(&info).unwrap();
        for phrase in forbidden {
            assert!(!serialized.contains(phrase), "{id}: {phrase}");
        }
        if def.risk != CurioRisk::Quest {
            assert!(def.quest_supply.is_none(), "{id}");
            let first = &def.interactions[0];
            assert!(
                first.supply_id.is_none() && first.trigger_label.is_none(),
                "{id}"
            );
        }
        let mut triggers = std::collections::HashSet::new();
        for row in def.interactions {
            assert!(
                row.supply_id.is_none() || row.trigger_label.is_none(),
                "{id}"
            );
            assert!(triggers.insert((row.supply_id, row.trigger_label)), "{id}");
            assert!(!row.outcomes.is_empty(), "{id}");
            let mut total = 0.0;
            for outcome in row.outcomes {
                let (chance, effect) = outcome.text.split_once("% ").expect("probability prefix");
                let percent = chance.parse::<f64>().unwrap();
                assert!(percent > 0.0 && !effect.is_empty(), "{id}: {outcome:?}");
                total += percent;
            }
            // Each displayed probability may be rounded to one decimal place.
            let tolerance = row.outcomes.len() as f64 * 0.05 + 1e-9;
            assert!((total - 100.0).abs() <= tolerance, "{id}: {total}% {row:?}");
        }
    }
}

#[test]
fn key_curios_serialize_all_interactions_and_tones() {
    use serde_json::{Value, json};

    let loc = GameLocalization::fallback_only();
    let curio = |id: &str| {
        let info = CurioInfo::from_catalog(id, dd_hash_i32(id), &loc).unwrap();
        let value = serde_json::to_value(info).unwrap();
        for field in [
            "tip",
            "recommended_supply",
            "recommended_supply_name",
            "alt_supply",
            "alt_supply_name",
            "quest_supply",
            "quest_supply_name",
        ] {
            assert!(value.get(field).is_none(), "{id}: {field}");
        }
        value
    };
    let positive = |text: &str| json!({"text": text, "tone": "positive"});
    let negative = |text: &str| json!({"text": text, "tone": "negative"});
    let neutral = |text: &str| json!({"text": text, "tone": "neutral"});
    let bare = |outcomes: Vec<Value>| json!({"outcomes": outcomes});
    let supply = |id: &str, name: &str, outcomes: Vec<Value>| json!({"supply_id": id, "supply_name": name, "outcomes": outcomes});

    assert_eq!(
        curio("shallow_grave")["interactions"],
        json!([
            bare(vec![negative("50% 腐蚀"), negative("50% 随机疾病")]),
            supply("shovel", "铁铲", vec![positive("100% 宝石/祖产×3")]),
        ])
    );
    assert_eq!(
        curio("heirloom_chest")["interactions"],
        json!([
            bare(vec![
                positive("75% 祖产×2"),
                negative("12.5% 流血"),
                negative("12.5% 腐蚀")
            ]),
            supply("skeleton_key", "万能钥匙", vec![positive("100% 祖产×4")]),
            supply("antivenom", "解毒剂", vec![positive("100% 祖产×3")]),
        ])
    );
    assert_eq!(
        curio("locked_strongbox")["interactions"],
        json!([
            bare(vec![
                positive("50% 任意战利品×2"),
                negative("25% 流血"),
                negative("25% 腐蚀")
            ]),
            supply(
                "skeleton_key",
                "万能钥匙",
                vec![positive("100% 任意战利品×3")]
            ),
            supply(
                "shovel",
                "铁铲",
                vec![positive("66.7% 任意战利品×2"), neutral("33.3% 无")]
            ),
        ])
    );
    assert_eq!(
        curio("decorative_urn")["interactions"],
        json!([
            bare(vec![
                positive("44.4% 宝石/饰品×1 + 宝石×2"),
                negative("22.2% 腐蚀"),
                negative("7.4% 疾病「渐进咳嗽」"),
                negative("3.7% 随机疾病"),
                neutral("22.2% 无"),
            ]),
            supply(
                "holy_water",
                "圣水",
                vec![positive("100% 宝石/饰品×2 + 宝石×2")]
            ),
            supply("shovel", "铁铲", vec![negative("100% 负面特质「负罪感」")]),
        ])
    );
    let altar = curio("shamblers_altar");
    assert_eq!(altar["risk"], "danger");
    assert!(altar.get("note").is_none());
    assert_eq!(
        altar["interactions"],
        json!([
            bare(vec![neutral("100% 无")]),
            supply("torch", "火把", vec![negative("100% 召唤跛行者")]),
        ])
    );
    let stash = curio("secret_stash");
    assert_eq!(stash["note"], "仅出现在密室。");
    assert_eq!(
        stash["interactions"],
        json!([
            bare(vec![positive("100% 金币/宝石×3")]),
            supply(
                "skeleton_key",
                "万能钥匙",
                vec![positive("100% 收藏家饰品或困惑三角体×3")]
            ),
        ])
    );
    assert_eq!(
        curio("holy_fountain")["interactions"],
        json!([
            bare(vec![
                positive("50% 压力-10、清除状态、治疗5"),
                positive("50% 金币/宝石×2")
            ]),
            supply(
                "holy_water",
                "圣水",
                vec![positive("100% 压力-20、清除状态、治疗12")]
            ),
        ])
    );
    assert_eq!(
        curio("cc_bone_pile")["interactions"][1],
        supply(
            "bandage",
            "绷带",
            vec![positive("100% 任意战利品×1 + 低概率血酿")]
        )
    );
    assert_eq!(
        curio("sacrificial_stone")["interactions"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        curio("cc_infested_egg_cluster")["interactions"][0]["outcomes"][0]["tone"],
        "negative"
    );
}

#[test]
fn quest_triggers_distinguish_item_labels_from_localized_supplies() {
    let mut loc = GameLocalization::fallback_only();
    loc.load_xml_str(
        r#"<root><language id="schinese">
        <entry id="str_inventory_title_supplytorch"><![CDATA[官方火把]]></entry>
    </language></root>"#,
    );
    for (id, label) in [
        ("corrupted_altar", "祝圣精华"),
        ("infected_corpse", "强效药膏"),
        ("protective_ward", "松果腺"),
        ("animalistic_shrine", "镐"),
        ("beacon", "赞颂之手"),
    ] {
        let info = CurioInfo::from_catalog(id, dd_hash_i32(id), &loc).unwrap();
        assert!(info.is_quest);
        assert!(info.quest_supply.is_none() && info.quest_supply_name.is_none());
        let row = &info.interactions[0];
        assert!(row.supply_id.is_none());
        assert_eq!(row.supply_name.as_deref(), Some(label));
    }

    let id = "cc_hive_quest";
    let hive = CurioInfo::from_catalog(id, dd_hash_i32(id), &loc).unwrap();
    assert_eq!(hive.quest_supply.as_deref(), Some("torch"));
    assert_eq!(hive.quest_supply_name.as_deref(), Some("官方火把"));
    assert_eq!(hive.interactions[0].supply_id, hive.quest_supply);
    assert_eq!(hive.interactions[0].supply_name, hive.quest_supply_name);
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
    assert_eq!(
        loc.curio_id_from_hash(xml_only_hash),
        Some("custom_xml_curio")
    );
    assert_eq!(loc.curio_name("custom_xml_curio"), "仅存在于XML的新奇物");
    assert_eq!(
        loc.curio_description("custom_xml_curio").as_deref(),
        Some("官方描述文本")
    );

    // Canonical game curio hash for Weald eerie spiderweb (`cosmic_spiderweb` = -2101263498)
    assert_eq!(dd_hash_i32("cosmic_spiderweb"), -2_101_263_498);
    assert_eq!(
        loc.curio_id_from_hash(-2_101_263_498),
        Some("cosmic_spiderweb")
    );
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

    // The demo localizes the trigger while retaining the catalog outcomes.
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
    let water = &fountain.interactions[1];
    assert_eq!(water.supply_id.as_deref(), Some("holy_water"));
    assert_eq!(water.supply_name.as_deref(), Some("官方圣水"));
    assert_eq!(water.outcomes[0].text, "100% 压力-20、清除状态、治疗12");
    assert!(fountain.note.is_none());
    assert!(fountain.quest_supply.is_none());
    assert!(
        snap.alerts
            .iter()
            .any(|a| a.message.contains("官方铁铲短缺")),
        "tactical alerts should use localized supply names: {:?}",
        snap.alerts
    );
}

#[test]
fn mash_catalog_resolves_base_dlc_named_and_boss_encounters() {
    let mut loc = GameLocalization::fallback_only();
    loc.load_xml_str(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<root>
  <language id="schinese">
    <entry id="str_monstername_fungal_bloat_B"><![CDATA[真菌撕扯者]]></entry>
    <entry id="str_monstername_fungal_artillery_B"><![CDATA[真菌炮台]]></entry>
    <entry id="str_monstername_crone_B"><![CDATA[老巫妪]]></entry>
    <entry id="str_monstername_spider_webber_B"><![CDATA[巨型结网蛛]]></entry>
    <entry id="str_monstername_spider_spitter_B"><![CDATA[巨型喷毒蛛]]></entry>
    <entry id="str_monstername_carrion_eater_big_A"><![CDATA[大型食腐虫]]></entry>
    <entry id="str_monstername_sycophant_B"><![CDATA[谄媚者]]></entry>
    <entry id="str_monstername_tick_zombie_B"><![CDATA[祈求者]]></entry>
    <entry id="str_monstername_castellan_B"><![CDATA[城主]]></entry>
    <entry id="str_monstername_cauldron_empty_B"><![CDATA[大锅]]></entry>
    <entry id="str_monstername_hag_B"><![CDATA[女巫]]></entry>
  </language>
</root>"#,
    );

    let mut mash = MashCatalog::empty();
    mash.load_table_str(
        "weald",
        3,
        r#"
hall: .chance 2 .types spider_webber_B spider_webber_B spider_spitter_B
room: .chance 1 .types fungal_bloat_B fungal_bloat_B fungal_artillery_B crone_B
boss: .chance 1 .types cauldron_empty_B hag_B
"#,
    );
    // Merging a DLC supplement with both hall: and named: must NOT shift base hall indices!
    mash.merge_named_str(
        "weald",
        3,
        r#"
hall: .chance 0.5 .types sycophant_B
named: .name infested_egg_cluster_1 .chance 1 .types tick_zombie_B sycophant_B castellan_B
"#,
    );

    // Base hall index 0 stays intact
    let hall = mash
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
        .expect("hall encounter");
    assert_eq!(hall.summary, "巨型结网蛛 ×2、巨型喷毒蛛");

    // Room battle + curio (mash_type = 1, mash_index = 0)
    let room = mash
        .resolve_tile_encounter(
            "weald",
            3,
            AreaKind::Room,
            TileContent::BattleAndCurio,
            Some(1),
            Some(0),
            None,
            &[],
            &loc,
        )
        .expect("room encounter");
    assert_eq!(room.summary, "真菌撕扯者 ×2、真菌炮台、老巫妪");
    assert_eq!(room.monster_ids.len(), 4);

    // DLC named encounter lookup
    let named = mash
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
        .expect("named DLC encounter");
    assert_eq!(named.mash_type, "named");
    assert_eq!(named.summary, "祈求者、谄媚者、城主");

    // Boss goal fallback
    let boss = mash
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
        .expect("boss goal encounter");
    assert_eq!(boss.summary, "大锅、女巫");

    // Legacy Warrens typo alias still resolves to official Chinese name
    assert_eq!(loc.monster_name("carrion_eater_large_A"), "大型食腐虫");
}

#[test]
fn reversed_corridor_pathfinding_and_auto_plan_backtracking() {
    let mut snap = build_demo_expedition();

    // Simulate stepping 1 step out of rm_f into cr_e (endpoints: rm_e at tile0, rm_f at tile5),
    // which Darkest Dungeon stores as `reversed = true`, `areatile = 0` -> resolved `in_tile_index = Some(5)`.
    {
        let cr_e = snap.map.areas.get_mut("cr_e").unwrap();
        cr_e.reversed = true;
        cr_e.knowledge = Knowledge::Visited;
        cr_e.tiles[5].knowledge = Knowledge::Visited;
    }
    snap.in_area = "cr_e".into();
    snap.in_tile_index = Some(5);
    snap.last_room_id = Some("rm_f".into());

    // 1. Point-to-point route back to origin room rm_f: 1 step, 0 corridor tiles, 0 battles!
    let back_to_f =
        compute_route_from_tile(&snap.map, &snap.in_area, snap.in_tile_index, "rm_f", None)
            .expect("route back to rm_f");
    assert_eq!(back_to_f.areas, vec!["cr_e", "rm_f"]);
    assert_eq!(back_to_f.tiles.len(), 2);
    assert_eq!(back_to_f.tiles[0].tile_index, 5);
    assert_eq!(back_to_f.rooms_crossed, 1);
    assert_eq!(back_to_f.corridor_tiles, 0);
    assert_eq!(back_to_f.battles, 0);

    // 2. Point-to-point route across cr_e to opposite room rm_e: 5 remaining corridor tiles + cr_e[2] & rm_e battles!
    let across_to_e =
        compute_route_from_tile(&snap.map, &snap.in_area, snap.in_tile_index, "rm_e", None)
            .expect("route across cr_e to rm_e");
    assert_eq!(across_to_e.areas, vec!["cr_e", "rm_e"]);
    assert_eq!(across_to_e.tiles.first().unwrap().tile_index, 5);
    assert_eq!(across_to_e.rooms_crossed, 1);
    assert_eq!(across_to_e.corridor_tiles, 5); // tile4..=tile0
    assert_eq!(across_to_e.battles, 2); // cr_e[2] + rm_e[0]

    // 3. Intra-corridor route from cr_e[5] to cr_e[3] (before cr_e[2] battle): 2 corridor steps, 0 battles
    let intra = compute_route_from_tile(
        &snap.map,
        &snap.in_area,
        snap.in_tile_index,
        "cr_e",
        Some(3),
    )
    .expect("intra-corridor route");
    assert_eq!(intra.areas, vec!["cr_e"]);
    assert_eq!(intra.corridor_tiles, 2);
    assert_eq!(intra.rooms_crossed, 0);
    assert_eq!(intra.battles, 0);
    assert_eq!(intra.tiles.len(), 3); // tile5 -> tile4 -> tile3

    // 4. Auto-planner starting at cr_e[5] (`reversed = true`, `last_room_id = rm_f`):
    // Walks forward 1 step (`5 -> 4`, NOT backtrack) to pick up holy_relic at cr_e[4],
    // turns around at cr_e[4] and backtracks (`4 -> 5 -> rm_f`) to avoid cr_e[2] & rm_e battles!
    let plan = compute_auto_plan(&snap, PlanMode::FastestQuest)
        .expect("fastest quest from reversed corridor");
    assert_eq!(plan.start_area, "cr_e");
    assert_eq!(plan.start_tile_index, 5);
    assert_eq!(plan.battles, 2); // only rm_g & rm_d mandatory battles
    assert!(
        !plan.steps[1].is_backtrack,
        "step 5->4 is forward in reversed corridor"
    );
    assert!(
        plan.steps[1].is_turnaround,
        "turnaround must occur at cr_e[4]"
    );
    assert!(plan.steps[2].is_backtrack, "step 4->5 is backtrack");
    assert!(
        plan.steps[3].is_backtrack,
        "re-entering origin room rm_f is backtrack"
    );
    let cr_e_wp = plan
        .waypoints
        .iter()
        .find(|w| w.area_id == "cr_e")
        .expect("cr_e waypoint");
    assert!(cr_e_wp.will_backtrack_after);
    assert_eq!(cr_e_wp.return_room_id.as_deref(), Some("rm_f"));

    // 5. Immediate retreat from cr_e[5] -> rm_f when cr_e[4] relic was already collected:
    snap.map.areas.get_mut("cr_e").unwrap().tiles[4].curio = None;
    snap.map.areas.get_mut("cr_e").unwrap().tiles[4].content = TileContent::Empty;
    let retreat_plan = compute_auto_plan(&snap, PlanMode::FastestQuest)
        .expect("immediate retreat from reversed corridor");
    assert_eq!(retreat_plan.steps[0].area_id, "cr_e");
    assert_eq!(retreat_plan.steps[0].tile_index, 5);
    assert!(retreat_plan.steps[0].is_turnaround);
    assert_eq!(retreat_plan.steps[1].area_id, "rm_f");
    assert!(retreat_plan.steps[1].is_backtrack);
}

#[test]
fn planner_bounty_raid_opens_guarded_chests_and_skips_unneeded_battles() {
    let snap = build_demo_expedition();
    let safe_plan = compute_auto_plan(&snap, PlanMode::SafeMaxProfit).expect("safe plan");
    let bounty_plan = compute_auto_plan(&snap, PlanMode::BountyRaid).expect("bounty plan");

    assert_eq!(PlanMode::FastestQuest.name_zh(), "速通撤离");
    assert_eq!(PlanMode::SafeMaxProfit.name_zh(), "潜行搜刮");
    assert_eq!(PlanMode::BountyRaid.name_zh(), "赏金攻坚");

    // 1. BountyRaid completes all 3 targets, collects extra loot and avoids
    //    meaningless empty battles (rm_h, cr_h[4], cr_l[2])!
    assert!(bounty_plan.feasible);
    assert!(!bounty_plan.completed);
    assert_eq!(bounty_plan.extra_battles, 1); // rm_e guards one room pickup.
    assert_eq!(bounty_plan.unscouted_traps, 0);
    assert_eq!(bounty_plan.expected_loot.heirloom, 24.41);
    assert_eq!(bounty_plan.expected_loot.wealth, 12.91);
    assert!(
        bounty_plan.expected_loot.total() > safe_plan.expected_loot.total(),
        "bounty_raid expected loot ({:?}) should exceed safe_max_profit ({:?})",
        bounty_plan.expected_loot,
        safe_plan.expected_loot
    );
    // One cabinet cannot justify both cr_k[4] and the fight in rm_j.
    assert!(!bounty_plan.steps.iter().any(|s| s.area_id == "rm_j"));
    assert!(bounty_plan.waypoints.iter().any(|w| w.area_id == "rm_d"));
    assert!(bounty_plan.waypoints.iter().any(|w| w.area_id == "rm_g"));
    assert!(
        bounty_plan
            .waypoints
            .iter()
            .any(|w| w.area_id == "cr_e" && w.tile_index == 4)
    );
    assert!(bounty_plan.waypoints.iter().any(|w| w.area_id == "sec0"));
    assert!(
        bounty_plan.waypoints.iter().any(|w| w.area_id == "rm_e"
            && w.has_battle
            && w.recommended_supply.as_deref() == Some("skeleton_key")),
        "expected BountyRaid to raid BattleAndTreasure room rm_e with skeleton_key"
    );
    // These fights block neither required objectives nor additional treasure.
    assert!(!bounty_plan.steps.iter().any(|s| s.area_id == "rm_h"));
    assert!(
        !bounty_plan
            .steps
            .iter()
            .any(|s| s.area_id == "cr_h" && s.tile_index == 4)
    );
    assert!(
        !bounty_plan
            .steps
            .iter()
            .any(|s| s.area_id == "cr_l" && s.tile_index == 2)
    );

    // 2. Remove the competing heirloom chest to put rm_c on the minimum-battle
    // route, then gate both approaches to the secret room behind an extra fight.
    let mut gated_snap = build_demo_expedition();
    let room = &mut gated_snap.map.areas.get_mut("rm_e").unwrap().tiles[0];
    room.content = TileContent::Battle;
    room.curio = None;
    gated_snap.map.areas.get_mut("cr_i").unwrap().tiles[2].content = TileContent::Battle;
    gated_snap.map.areas.get_mut("cr_i").unwrap().tiles[4].content = TileContent::Battle;

    let safe_gated =
        compute_auto_plan(&gated_snap, PlanMode::SafeMaxProfit).expect("safe on gated sec0");
    assert_eq!(safe_gated.extra_battles, 0);
    assert!(
        !safe_gated.waypoints.iter().any(|w| w.area_id == "sec0"),
        "SafeMaxProfit must skip battle-gated secret room"
    );

    let bounty_gated =
        compute_auto_plan(&gated_snap, PlanMode::BountyRaid).expect("bounty on gated sec0");
    assert!(
        bounty_gated.waypoints.iter().any(|w| w.area_id == "sec0"),
        "BountyRaid must break through optional battle for the secret room"
    );
    assert!(bounty_gated.extra_battles >= 1);

    // Neither chest can be opened safely without keys, antivenom or shovels.
    let mut no_key_snap = build_demo_expedition();
    no_key_snap.supplies.remove("skeleton_key");
    no_key_snap.supplies.remove("antivenom");
    no_key_snap.supplies.remove("shovel");
    let bounty_no_key =
        compute_auto_plan(&no_key_snap, PlanMode::BountyRaid).expect("bounty without keys");
    assert_eq!(bounty_no_key.extra_battles, 0);
    assert!(!bounty_no_key.waypoints.iter().any(|w| w.area_id == "rm_e"));
    assert!(!bounty_no_key.steps.iter().any(|s| s.area_id == "rm_j"));
    assert!(!bounty_no_key.steps.iter().any(|s| s.area_id == "rm_h"));

    // 4. Post-Quest Completion: when only empty battles remain, return immediately with 0 steps & 0 battles.
    let mut empty_post = build_demo_expedition();
    for area in empty_post.map.areas.values_mut() {
        for tile in &mut area.tiles {
            tile.curio = None;
            if matches!(
                tile.content,
                TileContent::Curio
                    | TileContent::SecretTreasure
                    | TileContent::QuestRoom
                    | TileContent::SecretEntrance
            ) {
                tile.content = TileContent::Empty;
            } else if matches!(
                tile.content,
                TileContent::BattleAndCurio
                    | TileContent::BattleAndTreasure
                    | TileContent::BattleAndQuestCurio
            ) {
                tile.content = TileContent::Battle;
            }
        }
    }
    let post_empty_plan =
        compute_auto_plan(&empty_post, PlanMode::BountyRaid).expect("post-quest only battles");
    assert!(post_empty_plan.completed);
    assert_eq!(post_empty_plan.total_steps, 0);
    assert_eq!(post_empty_plan.battles, 0);
}

// A single corridor from rm_a to rm_b, with no remaining quest objectives.
fn bounty_corridor() -> ExpeditionSnapshot {
    let mut snap = build_demo_expedition();
    snap.in_area = "rm_a".into();
    snap.map
        .areas
        .retain(|id, _| matches!(id.as_str(), "rm_a" | "rm_b" | "cr_a"));
    let tiles = &mut snap.map.areas.get_mut("cr_a").unwrap().tiles;
    tiles[2].curio = None;
    tiles[2].content = TileContent::Empty;
    snap
}

fn put_curio(snap: &mut ExpeditionSnapshot, area: &str, pos: usize, id: &str) {
    let curio = CurioInfo::from_catalog(id, dd_hash_i32(id), &GameLocalization::fallback_only())
        .expect("test curio exists in catalog");
    let tile = &mut snap.map.areas.get_mut(area).unwrap().tiles[pos];
    tile.content = TileContent::Curio;
    tile.curio = Some(curio);
}

const PLAN_MODES: [PlanMode; 3] = [
    PlanMode::FastestQuest,
    PlanMode::SafeMaxProfit,
    PlanMode::BountyRaid,
];

fn assert_boss_finish(plan: &AutoRoutePlan, room: &str) {
    assert!(plan.feasible && !plan.completed, "{:?}", plan.mode);
    assert_eq!(plan.steps.last().unwrap().area_id, room);
    let boss = plan.waypoints.last().unwrap();
    assert_eq!(boss.kind, WaypointKind::Boss);
    assert_eq!(boss.area_id, room);
    assert_eq!(boss.step_index, plan.total_steps);
    assert!(boss.has_battle);
    if plan.mode == PlanMode::SafeMaxProfit {
        assert_eq!(plan.extra_battles, 0);
    }
}

#[test]
fn all_modes_finish_at_boss_encounters_on_plain_battle_tiles() {
    let loc = GameLocalization::fallback_only();
    for (quest, goal, mash_type, name, monster) in [
        ("kill_boss", "kill_hag_A", "boss", None, "hag_A"),
        (
            "kill_boss",
            "kill_crow_A",
            "named",
            Some("crow_1"),
            "crow_A",
        ),
        (
            "kill_statue",
            "kill_statue_C",
            "named",
            Some("named_statue_boss_1"),
            "statue_head_C",
        ),
    ] {
        let mut snap = build_demo_expedition();
        snap.quest_type = quest.into();
        snap.goal_ids = vec![goal.into()];
        let tile = &mut snap.map.areas.get_mut("rm_g").unwrap().tiles[0];
        tile.content = TileContent::Battle;
        tile.curio = None;
        tile.encounter = Some(build_encounter_info(
            mash_type,
            Some(0),
            name.map(str::to_owned),
            &[monster.into()],
            &loc,
        ));
        for mode in PLAN_MODES {
            assert_boss_finish(&compute_auto_plan(&snap, mode).unwrap(), "rm_g");
        }
    }
}

#[test]
fn courtyard_boss_and_chest_share_one_waypoint_and_one_key() {
    let mut snap = bounty_corridor();
    snap.quest_type = "kill_boss".into();
    snap.goal_ids = vec!["kill_countess_D".into()];
    snap.dungeon_id = "courtyard".into();
    snap.supplies.clear();
    set_supply_stock(&mut snap, "skeleton_key", "万能钥匙", 1);
    put_curio(&mut snap, "rm_b", 0, "cc_treasure_chest");
    let tile = &mut snap.map.areas.get_mut("rm_b").unwrap().tiles[0];
    tile.content = TileContent::BattleAndTreasure;
    tile.is_boss = true;

    for mode in PLAN_MODES {
        let plan = compute_auto_plan(&snap, mode).unwrap();
        assert_boss_finish(&plan, "rm_b");
        assert_eq!((plan.waypoints.len(), plan.curios_collected), (1, 1));
        let boss = &plan.waypoints[0];
        assert_eq!(boss.expected_loot, plan.expected_loot);
        assert_eq!(boss.expected_loot.heirloom, 9.84); // (2 + 48/178) * 26/6
        assert_eq!(boss.expected_loot.wealth, 0.49); // 88/178
        assert_eq!(
            boss.planned_curio_action,
            Some(PlannedCurioAction::Supply {
                supply_id: "skeleton_key".into(),
            })
        );
        assert_eq!(plan.supplies_needed.len(), 1);
        assert_eq!(plan.supplies_needed[0].id, "skeleton_key");
        assert_eq!(plan.supplies_needed[0].needed, 1);
    }
}

#[test]
fn cleared_boss_finishes_the_quest_but_allows_safe_pickups() {
    let mut snap = bounty_corridor();
    snap.quest_type = "kill_boss".into();
    snap.goal_ids = vec!["kill_hag_A".into()];
    put_curio(&mut snap, "cr_a", 2, "crate");
    for content in [TileContent::Empty, TileContent::EmptyRoom] {
        let tile = &mut snap.map.areas.get_mut("rm_b").unwrap().tiles[0];
        tile.content = content;
        tile.is_boss = true;
        tile.encounter = Some(build_encounter_info(
            "boss",
            Some(0),
            None,
            &["hag_A".into()],
            &GameLocalization::fallback_only(),
        ));
        for mode in PLAN_MODES {
            let plan = compute_auto_plan(&snap, mode).unwrap();
            assert!(plan.feasible && plan.completed, "{content:?} {mode:?}");
            assert_eq!(plan.battles, 0);
            assert!(
                plan.waypoints
                    .iter()
                    .all(|wp| wp.kind != WaypointKind::Boss)
            );
            if mode == PlanMode::FastestQuest {
                assert_eq!(plan.total_steps, 0);
            } else {
                assert_eq!(plan.curios_collected, 1);
            }
        }
    }
}

fn assert_ignored_on_boss_path(ids: &[&str], supplies: &[&str]) {
    let mut snap = bounty_corridor();
    snap.quest_type = "kill_boss".into();
    snap.map.areas.get_mut("rm_b").unwrap().tiles[0].content = TileContent::BossBattle;
    snap.supplies.clear();
    for supply in supplies {
        set_supply_stock(&mut snap, supply, supply, 1);
    }
    for id in ids {
        put_curio(&mut snap, "cr_a", 2, id);
        for mode in PLAN_MODES {
            let plan = compute_auto_plan(&snap, mode).unwrap();
            assert!(
                plan.steps
                    .iter()
                    .any(|s| s.area_id == "cr_a" && s.tile_index == 2)
            );
            assert_eq!(plan.waypoints.len(), 1, "{mode:?} {id}");
            assert_eq!(plan.waypoints[0].kind, WaypointKind::Boss);
            assert!(plan.expected_loot.is_empty(), "{mode:?} {id}");
            assert_eq!(plan.curios_collected, 0, "{mode:?} {id}");
            assert!(plan.supplies_needed.is_empty(), "{mode:?} {id}");
            assert!(plan.warnings.is_empty(), "{mode:?} {id}");
        }
    }
}

#[test]
fn safe_probabilistic_curios_are_routed_at_their_expected_yields() {
    // Crypts L3: H = 4 heirlooms, CH = 2/5 H + 3/5 wealth,
    // A = (48 H + 88 wealth) / 174. The shovel yields 2 A with probability 2/3.
    for (id, heirloom, wealth, action) in [
        ("crate", 3.0, 0.0, PlannedCurioAction::Bare),
        ("sack", 0.0, 0.75, PlannedCurioAction::Bare),
        ("discarded_pack", 0.0, 1.2, PlannedCurioAction::Bare),
        ("ancient_coffin", 1.6, 0.6, PlannedCurioAction::Bare),
        ("holy_fountain", 0.0, 1.0, PlannedCurioAction::Bare),
        (
            "locked_strongbox",
            1.47,
            0.67,
            PlannedCurioAction::Supply {
                supply_id: "shovel".into(),
            },
        ),
    ] {
        let mut snap = bounty_corridor();
        snap.supplies.remove("skeleton_key");
        put_curio(&mut snap, "cr_a", 2, id);
        for mode in [PlanMode::SafeMaxProfit, PlanMode::BountyRaid] {
            let plan = compute_auto_plan(&snap, mode).unwrap();
            assert_eq!(plan.waypoints.len(), 1, "{mode:?} {id}");
            let wp = &plan.waypoints[0];
            assert_eq!((wp.area_id.as_str(), wp.tile_index), ("cr_a", 2));
            assert_eq!(
                wp.planned_curio_action.as_ref(),
                Some(&action),
                "{mode:?} {id}"
            );
            assert_eq!(wp.expected_loot.heirloom, heirloom, "{mode:?} {id}");
            assert_eq!(wp.expected_loot.wealth, wealth, "{mode:?} {id}");
            assert_eq!(plan.expected_loot, wp.expected_loot);
            if action == PlannedCurioAction::Bare {
                assert!(plan.supplies_needed.is_empty(), "{mode:?} {id}");
            }
        }
    }
}

#[test]
fn planner_never_selects_a_catalog_interaction_with_negative_outcomes() {
    // Loot on the boss tile shares the required waypoint.
    let mut snap = bounty_corridor();
    snap.quest_type = "kill_boss".into();
    for def in CURIO_DEFS.iter().filter(|def| def.risk != CurioRisk::Quest) {
        put_curio(&mut snap, "rm_b", 0, def.id);
        snap.map.areas.get_mut("rm_b").unwrap().tiles[0].content = TileContent::BossBattle;
        for row in def.interactions {
            snap.supplies.clear();
            if let Some(id) = row.supply_id {
                set_supply_stock(&mut snap, id, id, 1);
            }
            for mode in PLAN_MODES {
                let plan = compute_auto_plan(&snap, mode).unwrap();
                assert_eq!(plan.waypoints.len(), 1, "{mode:?} {}", def.id);
                let wp = &plan.waypoints[0];
                assert_eq!(wp.kind, WaypointKind::Boss);
                let selected = match &wp.planned_curio_action {
                    None => {
                        assert_eq!(plan.curios_collected, 0);
                        continue;
                    }
                    Some(PlannedCurioAction::Bare) => None,
                    Some(PlannedCurioAction::Supply { supply_id }) => Some(supply_id.as_str()),
                };
                let interaction = def
                    .interactions
                    .iter()
                    .find(|r| r.supply_id == selected && r.trigger_label.is_none())
                    .unwrap_or_else(|| panic!("unknown interaction {} {selected:?}", def.id));
                assert!(
                    interaction
                        .outcomes
                        .iter()
                        .all(|o| o.tone != OutcomeTone::Negative),
                    "{mode:?} selected unsafe interaction {} {selected:?}",
                    def.id
                );
            }
        }
    }
}

#[test]
fn risky_bare_interactions_are_ignored_even_on_the_quest_path() {
    assert_ignored_on_boss_path(
        &[
            "unlocked_strongbox",
            "heirloom_chest",
            "locked_strongbox",
            "lost_luggage",
            "sarcophagus",
            "travellers_tent",
        ],
        &[],
    );
}

#[test]
fn utility_food_and_trinket_interactions_are_ignored_even_with_supplies() {
    assert_ignored_on_boss_path(
        &[
            "confession_booth",
            "pristine_fountain",
            "altar_of_light",
            "suit_of_armor",
            "beast_carcass",
            "sconce",
            "cc_shrew_elder",
            "cc_shrew_hooded",
            "cc_wine_crate",
            "trinket_chest",
            "eerie_coral",
            "moonshine_barrel",
            "eldritch_altar",
            "troubling_effigy",
            "cc_damned_fountain",
            "fish_idol",
            "pile_of_scrolls",
            "cc_egg_cluster",
            "brackish_tidepool",
            "skull_altar",
            "ships_figurehead",
        ],
        &[
            "holy_water",
            "medicinal_herbs",
            "the_blood",
            "shovel",
            "antivenom",
            "torch",
        ],
    );
    assert_ignored_on_boss_path(&["giant_oyster", "alchemy_table"], &["dog_treats", "torch"]);
}

#[test]
fn secret_stash_counts_three_gems_with_or_without_a_key() {
    let mut snap = bounty_corridor();
    snap.supplies.clear();
    put_curio(&mut snap, "rm_b", 0, "secret_stash");
    snap.map.areas.get_mut("rm_b").unwrap().tiles[0].content = TileContent::SecretTreasure;
    for keys in [0, 1] {
        set_supply_stock(&mut snap, "skeleton_key", "万能钥匙", keys);
        let plan = compute_auto_plan(&snap, PlanMode::SafeMaxProfit).unwrap();
        assert_eq!(plan.expected_loot.wealth, 3.0);
        assert_eq!(plan.expected_loot.heirloom, 0.0);
        assert_eq!(plan.supplies_needed.len(), keys as usize);
        assert_eq!(plan.waypoints.len(), 1);
        let wp = &plan.waypoints[0];
        assert_eq!(wp.kind, WaypointKind::SecretTreasure);
        let action = if keys == 0 {
            serde_json::json!({"type": "bare"})
        } else {
            serde_json::json!({"type": "supply", "supply_id": "skeleton_key"})
        };
        assert_eq!(
            serde_json::to_value(wp).unwrap()["planned_curio_action"],
            action
        );
    }
}

#[test]
fn quest_actions_reserve_supplies_before_optional_loot() {
    let mut snap = bounty_corridor();
    snap.quest_type = "activate".into();
    snap.supplies.clear();
    set_supply_stock(&mut snap, "torch", "火把", 1);
    put_curio(&mut snap, "cr_a", 1, "cc_hive");
    put_curio(&mut snap, "cr_a", 3, "reliquary");
    put_curio(&mut snap, "rm_b", 0, "cc_hive_quest");
    for mode in PLAN_MODES {
        let plan = compute_auto_plan(&snap, mode).unwrap();
        assert_eq!(plan.waypoints.len(), 2);
        assert!(
            plan.waypoints
                .iter()
                .all(|wp| wp.kind == WaypointKind::Quest)
        );
        assert_eq!(
            plan.waypoints[0].planned_curio_action,
            Some(PlannedCurioAction::Bare)
        );
        assert_eq!(
            plan.waypoints[1].planned_curio_action,
            Some(PlannedCurioAction::Supply {
                supply_id: "torch".into()
            })
        );
        assert_eq!(plan.supplies_needed.len(), 1);
        assert_eq!(plan.supplies_needed[0].id, "torch");
        assert_eq!(plan.supplies_needed[0].needed, 1);
        assert!(plan.expected_loot.is_empty());
        assert_eq!(plan.curios_collected, 0);
        assert!(plan.warnings.is_empty());
    }
}

#[test]
fn room_objectives_only_mark_an_actually_selected_curio() {
    for (quest, content, kind) in [
        (
            "cleanse",
            TileContent::BattleAndTreasure,
            WaypointKind::CleanseBattle,
        ),
        ("explore", TileContent::Curio, WaypointKind::ExploreRoom),
        ("kill_boss", TileContent::BossBattle, WaypointKind::Boss),
    ] {
        let mut snap = bounty_corridor();
        snap.quest_type = quest.into();
        for (id, action) in [
            (None, None),
            (Some("confession_booth"), None),
            (Some("holy_fountain"), Some(PlannedCurioAction::Bare)),
            (Some("ancestors_knapsack"), Some(PlannedCurioAction::Bare)),
            (
                Some("heirloom_chest"),
                Some(PlannedCurioAction::Supply {
                    supply_id: "skeleton_key".into(),
                }),
            ),
        ] {
            if let Some(id) = id {
                put_curio(&mut snap, "rm_b", 0, id);
            }
            let room = &mut snap.map.areas.get_mut("rm_b").unwrap().tiles[0];
            room.content = content;
            room.knowledge = Knowledge::Scouted;
            for mode in PLAN_MODES {
                let plan = compute_auto_plan(&snap, mode).unwrap();
                assert_eq!(plan.waypoints.len(), 1, "{quest} {id:?} {mode:?}");
                let wp = &plan.waypoints[0];
                assert_eq!(wp.kind, kind);
                assert_eq!(wp.planned_curio_action, action, "{quest} {id:?} {mode:?}");
                assert_eq!(wp.expected_loot.is_empty(), action.is_none());
                if action.is_none() {
                    assert!(
                        serde_json::to_value(wp)
                            .unwrap()
                            .get("planned_curio_action")
                            .is_none()
                    );
                    assert!(plan.supplies_needed.is_empty());
                }
            }
        }
    }
}

// The original corridor takes seven steps from rm_a to rm_b.
fn add_bypass(snap: &mut ExpeditionSnapshot, extra_steps: usize) {
    let mut bypass = snap.map.areas["cr_a"].clone();
    bypass.id = "bypass".into();
    let empty = bypass.tiles[2].clone();
    let exit = bypass.tiles.pop().unwrap();
    bypass.tiles[1] = empty.clone();
    bypass.tiles.resize(bypass.tiles.len() + extra_steps, empty);
    bypass.tiles.push(exit);
    for (i, tile) in bypass.tiles.iter_mut().enumerate() {
        tile.index = i;
        tile.key = format!("tile{i}");
    }
    snap.map.areas.insert(bypass.id.clone(), bypass);
}

fn assert_crossing(plan: &AutoRoutePlan, via: &str, steps: usize) {
    assert_eq!(plan.total_steps, steps, "{}", plan.summary);
    assert_eq!(plan.steps[0].area_id, "rm_a");
    assert!(plan.steps[1..steps].iter().all(|s| s.area_id == via));
    assert_eq!(plan.steps[steps].area_id, "rm_b");
}

mod fastest_loss {
    use super::*;
    use TileContent::{Battle, Empty, EmptyRoom, HungerCheck, Obstacle, QuestRoom, Trap};

    fn plan(snap: &ExpeditionSnapshot) -> AutoRoutePlan {
        let plan = compute_auto_plan(snap, PlanMode::FastestQuest).unwrap();
        assert!(plan.feasible && !plan.completed, "{}", plan.summary);
        assert_eq!(plan.extra_battles, 0, "{}", plan.summary);
        plan
    }

    fn stock(snap: &mut ExpeditionSnapshot, shovels: i32, food: i32) {
        set_supply_stock(snap, "shovel", "铁铲", shovels);
        set_supply_stock(snap, "food", "食物", food);
    }

    fn crossing(direct: TileContent, extra_steps: usize) -> ExpeditionSnapshot {
        let mut snap = bounty_corridor();
        add_bypass(&mut snap, extra_steps);
        snap.map.areas.get_mut("rm_b").unwrap().tiles[0].content = QuestRoom;
        let tile = &mut snap.map.areas.get_mut("cr_a").unwrap().tiles[1];
        tile.content = direct;
        tile.knowledge = Knowledge::Hidden;
        snap.hunger_room_buffer = 0;
        snap
    }

    #[test]
    fn combat_outweighs_long_detours_even_with_supply_losses() {
        for hazard in [Battle, Trap] {
            let mut snap = crossing(hazard, 20);
            for (event, shovels, food) in [
                (Empty, 0, 0),
                (Obstacle, 1, 0),
                (Obstacle, 0, 0),
                (HungerCheck, 0, 4),
                (HungerCheck, 0, 0),
            ] {
                stock(&mut snap, shovels, food);
                snap.map.areas.get_mut("bypass").unwrap().tiles[2].content = event;
                let route = plan(&snap);
                assert_crossing(&route, "bypass", 27);
                assert_eq!((route.battles, route.unscouted_traps), (0, 0));
                assert_eq!(route.obstacles, usize::from(event == Obstacle));
                assert_eq!(route.hunger_checks, usize::from(event == HungerCheck));
            }
        }
    }

    #[test]
    fn avoiding_obstacles_outweighs_distance_even_with_shovels() {
        let mut snap = crossing(Obstacle, 12);
        for shovels in [0, 1] {
            stock(&mut snap, shovels, 0);
            for event in [Empty, HungerCheck] {
                snap.map.areas.get_mut("bypass").unwrap().tiles[2].content = event;
                let route = plan(&snap);
                assert_crossing(&route, "bypass", 19);
                assert_eq!(route.obstacles, 0);
                assert_eq!(route.hunger_checks, usize::from(event == HungerCheck));
            }
        }
    }

    #[test]
    fn scouted_traps_and_buffered_checks_are_free() {
        let mut snap = crossing(Trap, 1);
        stock(&mut snap, 0, 0);
        let tiles = &mut snap.map.areas.get_mut("cr_a").unwrap().tiles;
        tiles[1].knowledge = Knowledge::Scouted;
        tiles[3].content = HungerCheck;
        snap.hunger_room_buffer = 1;
        let route = plan(&snap);
        assert_crossing(&route, "cr_a", 7);
        assert_eq!((route.traps, route.unscouted_traps), (1, 0));
        assert_eq!((route.hunger_checks, route.buffered_hunger_passes), (0, 1));
    }

    #[test]
    fn equal_obstacles_prefer_the_shorter_crossing_even_with_hunger() {
        let mut snap = crossing(Obstacle, 1);
        snap.map.areas.get_mut("bypass").unwrap().tiles[2].content = Obstacle;
        snap.map.areas.get_mut("cr_a").unwrap().tiles[3].content = HungerCheck;
        for shovels in [0, 1] {
            stock(&mut snap, shovels, 0);
            let route = plan(&snap);
            assert_crossing(&route, "cr_a", 7);
            assert_eq!((route.obstacles, route.hunger_checks), (1, 1));
        }
    }

    #[test]
    fn fewer_obstacles_win_even_when_the_party_has_enough_shovels() {
        let mut snap = crossing(Obstacle, 1);
        snap.map.areas.get_mut("cr_a").unwrap().tiles[3].content = Obstacle;
        let bypass = &mut snap.map.areas.get_mut("bypass").unwrap().tiles;
        bypass[1].content = Obstacle;
        bypass[3].content = HungerCheck;

        for shovels in [1, 2] {
            stock(&mut snap, shovels, 4);
            let route = plan(&snap);
            assert_crossing(&route, "bypass", 8);
            assert_eq!((route.obstacles, route.hunger_checks), (1, 1));
        }
    }

    fn add_room(snap: &mut ExpeditionSnapshot, id: &str, content: TileContent) {
        let mut room = snap.map.areas["rm_b"].clone();
        room.id = id.into();
        room.knowledge = Knowledge::Scouted;
        room.tiles[0].knowledge = Knowledge::Scouted;
        room.tiles[0].content = content;
        snap.map.areas.insert(room.id.clone(), room);
    }

    // Only endpoints connect these corridors, with one step per tile plus room entry.
    fn connect(snap: &mut ExpeditionSnapshot, id: &str, from: &str, to: &str, len: usize) {
        let mut hall = snap.map.areas["cr_a"].clone();
        hall.id = id.into();
        hall.endpoints = Some((from.into(), to.into()));
        hall.tiles = vec![hall.tiles[2].clone(); len];
        for (i, tile) in hall.tiles.iter_mut().enumerate() {
            tile.index = i;
            tile.key = format!("tile{i}");
        }
        snap.map.areas.insert(hall.id.clone(), hall);
    }

    #[test]
    fn running_out_of_food_changes_only_the_warning() {
        // Six steps via A -- H -- C -- D -- H -- B. Entering C and D consumes
        // both buffer rooms before the second check. The original cr_a takes seven.
        let mut snap = bounty_corridor();
        snap.hunger_room_buffer = 0;
        add_room(&mut snap, "rm_c", EmptyRoom);
        add_room(&mut snap, "rm_d", EmptyRoom);
        connect(&mut snap, "first", "rm_a", "rm_c", 1);
        connect(&mut snap, "middle", "rm_c", "rm_d", 1);
        connect(&mut snap, "last", "rm_d", "rm_b", 1);
        for id in ["first", "last"] {
            snap.map.areas.get_mut(id).unwrap().tiles[0].content = HungerCheck;
        }
        snap.map.areas.get_mut("rm_b").unwrap().tiles[0].content = QuestRoom;
        snap.map.areas.get_mut("cr_a").unwrap().tiles[1].content = Obstacle;

        for food in [0, 4, 7, 8] {
            stock(&mut snap, 1, food);
            let route = plan(&snap);
            assert_eq!((route.total_steps, route.obstacles), (6, 0));
            assert_eq!((route.hunger_checks, route.buffered_hunger_passes), (2, 0));
            let warning = route.warnings.iter().find(|w| w.contains("饥饿"));
            assert_eq!(warning.is_some(), food < 8);
            if let Some(warning) = warning {
                assert!(warning.contains("饥饿 ×2 (需 8 "));
                assert!(warning.ends_with(&format!("仅剩 {food}")));
            }
        }
    }

    #[test]
    fn travel_cost_mildly_penalizes_mid_corridor_backtracking() {
        // The first objective needs a round trip. Only returning from the
        // spur incurs backtracking. Five such steps cost one extra step.
        for (distance_to_b, depth, steps, backtrack) in [
            (7, 7, 21, 0),
            (7, 6, 20, 0),
            (6, 5, 16, 5), // Both cost 170, so fewer total steps wins.
            (7, 5, 17, 5),
        ] {
            let mut snap = bounty_corridor();
            add_room(&mut snap, "rm_c", EmptyRoom);
            connect(&mut snap, "cr_a", "rm_a", "rm_b", distance_to_b - 1);
            connect(&mut snap, "spur", "rm_a", "rm_c", 9);
            put_curio(&mut snap, "spur", depth - 1, "reliquary");
            snap.map.areas.get_mut("rm_b").unwrap().tiles[0].content = QuestRoom;
            let route = plan(&snap);
            assert_eq!(route.waypoints.len(), 2);
            assert_eq!(
                (route.total_steps, route.backtrack_steps),
                (steps, backtrack)
            );
        }
    }

    #[test]
    fn explore_skips_the_closest_battle_room() {
        // A and B visited, seven of eight leaves needed to reach 9/10.
        let mut snap = bounty_corridor();
        snap.quest_type = "explore".into();
        for i in 0..8 {
            let room = format!("leaf{i}");
            add_room(&mut snap, &room, if i == 0 { Battle } else { EmptyRoom });
            connect(&mut snap, &format!("branch{i}"), "rm_b", &room, i + 1);
        }
        let route = plan(&snap);
        assert_eq!(route.battles, 0);
        assert_eq!(route.waypoints.len(), 7);
        assert!(
            route
                .waypoints
                .iter()
                .all(|w| w.kind == WaypointKind::ExploreRoom)
        );
        assert!(route.steps.iter().all(|s| s.area_id != "leaf0"));
    }

    #[test]
    fn recrosses_cleared_hub_instead_of_fighting_on_shortcut() {
        let mut snap = bounty_corridor();
        add_room(&mut snap, "t1", QuestRoom);
        add_room(&mut snap, "t2", QuestRoom);
        connect(&mut snap, "left", "rm_b", "t1", 3);
        connect(&mut snap, "right", "rm_b", "t2", 5);
        connect(&mut snap, "shortcut", "t1", "t2", 3);
        snap.map.areas.get_mut("rm_b").unwrap().tiles[0].content = Battle;
        snap.map.areas.get_mut("shortcut").unwrap().tiles[1].content = Battle;

        let route = plan(&snap);
        assert_eq!(route.battles, 1);
        assert_eq!(route.waypoints.len(), 2);
        assert_eq!(
            route.steps.iter().filter(|s| s.area_id == "rm_b").count(),
            2
        );
        assert!(route.steps.iter().all(|s| s.area_id != "shortcut"));
    }

    #[test]
    fn collects_only_loot_on_the_quest_path() {
        let mut snap = bounty_corridor();
        add_room(&mut snap, "treasury", EmptyRoom);
        connect(&mut snap, "branch", "rm_a", "treasury", 1);
        put_curio(&mut snap, "treasury", 0, "secret_stash");
        snap.map.areas.get_mut("treasury").unwrap().tiles[0].content = TileContent::SecretTreasure;
        put_curio(&mut snap, "cr_a", 2, "crate");
        snap.map.areas.get_mut("rm_b").unwrap().tiles[0].content = QuestRoom;

        let route = plan(&snap);
        assert_crossing(&route, "cr_a", 7);
        assert_eq!(route.curios_collected, 1);
        assert_eq!(route.waypoints[0].area_id, "cr_a");
        assert_eq!(route.expected_loot.heirloom, 3.0);
        assert_eq!(route.expected_loot.wealth, 0.0);
    }
}

mod trap_routing {
    use super::*;

    const UNSCOUTED: [Knowledge; 2] = [Knowledge::Hidden, Knowledge::Unexplored];
    const REVEALED: [Knowledge; 2] = [Knowledge::Scouted, Knowledge::Visited];

    fn corridor(knowledge: Knowledge) -> ExpeditionSnapshot {
        let mut snap = bounty_corridor();
        let trap = &mut snap.map.areas.get_mut("cr_a").unwrap().tiles[1];
        trap.content = TileContent::Trap;
        trap.knowledge = knowledge;
        snap
    }

    fn quest_with_bypass(knowledge: Knowledge, extra_steps: usize) -> ExpeditionSnapshot {
        let mut snap = corridor(knowledge);
        add_bypass(&mut snap, extra_steps);
        snap.map.areas.get_mut("rm_b").unwrap().tiles[0].content = TileContent::QuestRoom;
        snap
    }

    fn assert_counts(
        plan: &AutoRoutePlan,
        battles: usize,
        traps: usize,
        unseen: usize,
        extra: usize,
    ) {
        assert!(plan.feasible, "{}", plan.summary);
        assert_eq!(plan.battles, battles, "{}", plan.summary);
        assert_eq!(plan.traps, traps, "{}", plan.summary);
        assert_eq!(plan.unscouted_traps, unseen, "{}", plan.summary);
        assert_eq!(plan.extra_battles, extra, "{}", plan.summary);
        if unseen == 0 {
            assert!(!plan.summary.contains("未侦查陷阱"));
        } else {
            assert!(plan.summary.contains(&format!("{unseen} 未侦查陷阱")));
        }
    }

    #[test]
    fn fastest_avoids_battles_and_unscouted_traps_on_either_detour() {
        for extra_steps in [5, 6] {
            let mut control = quest_with_bypass(Knowledge::Hidden, extra_steps);
            control.map.areas.get_mut("cr_a").unwrap().tiles[1].content = TileContent::Battle;
            let battle = compute_auto_plan(&control, PlanMode::FastestQuest).unwrap();
            assert_counts(&battle, 0, 0, 0, 0);
            for knowledge in UNSCOUTED {
                let snap = quest_with_bypass(knowledge, extra_steps);
                let plan = compute_auto_plan(&snap, PlanMode::FastestQuest).unwrap();
                assert_eq!(plan.total_steps, battle.total_steps, "{knowledge:?}");
                assert_crossing(&plan, "bypass", 7 + extra_steps);
                assert_counts(&plan, 0, 0, 0, 0);
            }
        }
    }

    #[test]
    fn fastest_revealed_traps_cost_nothing() {
        for knowledge in REVEALED {
            let mut snap = quest_with_bypass(knowledge, 1);
            // Two old 80-point penalties would outweigh the one-step saving.
            let second = &mut snap.map.areas.get_mut("cr_a").unwrap().tiles[3];
            second.content = TileContent::Trap;
            second.knowledge = knowledge;
            let plan = compute_auto_plan(&snap, PlanMode::FastestQuest).unwrap();
            assert_crossing(&plan, "cr_a", 7);
            assert_counts(&plan, 0, 2, 0, 0);
        }
    }

    #[test]
    fn safe_quest_avoids_unscouted_traps_even_on_long_detours() {
        for knowledge in UNSCOUTED {
            let snap = quest_with_bypass(knowledge, 10);
            let plan = compute_auto_plan(&snap, PlanMode::SafeMaxProfit).unwrap();
            assert_crossing(&plan, "bypass", 17);
            assert_counts(&plan, 0, 0, 0, 0);
        }
    }

    #[test]
    fn safe_quest_breaks_trap_and_battle_ties_by_loot_then_distance() {
        for (short, long) in [
            (TileContent::Trap, TileContent::Battle),
            (TileContent::Battle, TileContent::Trap),
        ] {
            let mut snap = quest_with_bypass(Knowledge::Hidden, 1);
            snap.map.areas.get_mut("cr_a").unwrap().tiles[1].content = short;
            let guard = &mut snap.map.areas.get_mut("bypass").unwrap().tiles[1];
            guard.content = long;
            guard.knowledge = Knowledge::Unexplored;

            let direct = compute_auto_plan(&snap, PlanMode::SafeMaxProfit).unwrap();
            assert_crossing(&direct, "cr_a", 7);

            put_curio(&mut snap, "bypass", 2, "ancestors_knapsack");
            let richer = compute_auto_plan(&snap, PlanMode::SafeMaxProfit).unwrap();
            assert_crossing(&richer, "bypass", 8);
            assert_eq!(richer.curios_collected, 1);
            assert!(!richer.expected_loot.is_empty());

            for (plan, guard) in [(&direct, short), (&richer, long)] {
                if guard == TileContent::Trap {
                    assert_counts(plan, 0, 1, 1, 0);
                } else {
                    assert_counts(plan, 1, 0, 0, 0);
                }
            }
        }
    }

    #[test]
    fn safe_sweep_blocks_only_unscouted_traps() {
        for knowledge in UNSCOUTED {
            let mut snap = corridor(knowledge);
            put_curio(&mut snap, "rm_b", 0, "heirloom_chest");
            let plan = compute_auto_plan(&snap, PlanMode::SafeMaxProfit).unwrap();
            assert!(plan.completed && plan.waypoints.is_empty());
            assert_eq!(plan.total_steps, 0);
            assert_counts(&plan, 0, 0, 0, 0);
        }

        // A one-step bypass exposes even a small residual trap surcharge.
        let mut snap = corridor(Knowledge::Scouted);
        add_bypass(&mut snap, 1);
        put_curio(&mut snap, "rm_b", 0, "heirloom_chest");
        snap.map.areas.get_mut("cr_a").unwrap().tiles[1].content = TileContent::Empty;
        let empty = compute_auto_plan(&snap, PlanMode::SafeMaxProfit).unwrap();
        assert_crossing(&empty, "cr_a", 7);
        assert_eq!(empty.expected_loot.heirloom, 16.0);
        for knowledge in REVEALED {
            let tile = &mut snap.map.areas.get_mut("cr_a").unwrap().tiles[1];
            tile.content = TileContent::Trap;
            tile.knowledge = knowledge;
            let plan = compute_auto_plan(&snap, PlanMode::SafeMaxProfit).unwrap();
            assert!(plan.completed);
            assert_eq!(
                serde_json::to_value(&plan.steps).unwrap(),
                serde_json::to_value(&empty.steps).unwrap()
            );
            assert_eq!(plan.expected_loot, empty.expected_loot);
            assert_counts(&plan, 0, 1, 0, 0);
        }
    }

    #[test]
    fn bounty_trap_requires_two_corridor_pickups_or_one_room() {
        for knowledge in UNSCOUTED {
            let mut snap = corridor(knowledge);
            put_curio(&mut snap, "cr_a", 3, "ancestors_knapsack");
            let skipped = compute_auto_plan(&snap, PlanMode::BountyRaid).unwrap();
            assert_counts(&skipped, 0, 0, 0, 0);
            assert_eq!((skipped.total_steps, skipped.curios_collected), (0, 0));

            put_curio(&mut snap, "cr_a", 4, "ancestors_knapsack");
            let two = compute_auto_plan(&snap, PlanMode::BountyRaid).unwrap();
            assert_counts(&two, 0, 1, 1, 1);
            assert_eq!(two.curios_collected, 2);

            let mut snap = corridor(knowledge);
            put_curio(&mut snap, "rm_b", 0, "heirloom_chest");
            let room = compute_auto_plan(&snap, PlanMode::BountyRaid).unwrap();
            assert_counts(&room, 0, 1, 1, 1);
            assert_eq!(room.expected_loot.heirloom, 16.0);
        }
    }

    #[test]
    fn bounty_serial_trap_and_battle_need_separate_rewards() {
        let mut snap = corridor(Knowledge::Unexplored);
        snap.map.areas.get_mut("cr_a").unwrap().tiles[2].content = TileContent::Battle;
        put_curio(&mut snap, "rm_b", 0, "heirloom_chest");
        let skipped = compute_auto_plan(&snap, PlanMode::BountyRaid).unwrap();
        assert_counts(&skipped, 0, 0, 0, 0);
        assert_eq!(skipped.total_steps, 0);

        snap.map.areas.get_mut("cr_a").unwrap().tiles[1].knowledge = Knowledge::Scouted;
        let scouted = compute_auto_plan(&snap, PlanMode::BountyRaid).unwrap();
        assert_counts(&scouted, 1, 1, 0, 1);
        assert_eq!(scouted.expected_loot.heirloom, 16.0);

        snap.map.areas.get_mut("cr_a").unwrap().tiles[1].knowledge = Knowledge::Unexplored;
        for i in [3, 4] {
            put_curio(&mut snap, "cr_a", i, "ancestors_knapsack");
        }
        let both = compute_auto_plan(&snap, PlanMode::BountyRaid).unwrap();
        assert_counts(&both, 1, 1, 1, 2);
        assert_eq!(both.curios_collected, 3);
    }

    #[test]
    fn bounty_uses_a_free_bypass_only_until_the_trap_is_revealed() {
        let mut snap = corridor(Knowledge::Hidden);
        add_bypass(&mut snap, 2);
        put_curio(&mut snap, "rm_b", 0, "heirloom_chest");
        let plan = compute_auto_plan(&snap, PlanMode::BountyRaid).unwrap();
        assert_crossing(&plan, "bypass", 9);
        assert_counts(&plan, 0, 0, 0, 0);
        assert_eq!(plan.expected_loot.heirloom, 16.0);

        for knowledge in REVEALED {
            snap.map.areas.get_mut("cr_a").unwrap().tiles[1].knowledge = knowledge;
            let direct = compute_auto_plan(&snap, PlanMode::BountyRaid).unwrap();
            assert_crossing(&direct, "cr_a", 7);
            assert_counts(&direct, 0, 1, 0, 0);
            assert_eq!(direct.expected_loot, plan.expected_loot);
        }
    }

    #[test]
    fn starting_on_an_unscouted_trap_is_free_in_all_modes() {
        let mut snap = corridor(Knowledge::Hidden);
        snap.in_area = "cr_a".into();
        snap.in_tile_index = Some(1);
        snap.map.areas.get_mut("rm_b").unwrap().tiles[0].content = TileContent::QuestRoom;
        for mode in PLAN_MODES {
            let plan = compute_auto_plan(&snap, mode).unwrap();
            assert_eq!(plan.steps[0].tile_index, 1);
            assert_eq!(plan.total_steps, 5, "{mode:?}");
            assert_eq!(plan.steps.last().unwrap().area_id, "rm_b");
            assert_counts(&plan, 0, 0, 0, 0);
        }
    }

    #[test]
    fn backtracking_counts_a_mandatory_trap_once_in_all_modes() {
        // From cr_a[3], collect the relic at [1] and return to rm_b via [2].
        let mut snap = bounty_corridor();
        snap.in_area = "cr_a".into();
        snap.in_tile_index = Some(3);
        snap.last_room_id = Some("rm_b".into());
        let trap = &mut snap.map.areas.get_mut("cr_a").unwrap().tiles[2];
        trap.content = TileContent::Trap;
        trap.knowledge = Knowledge::Unexplored;
        put_curio(&mut snap, "cr_a", 1, "reliquary");
        snap.map.areas.get_mut("rm_b").unwrap().tiles[0].content = TileContent::QuestRoom;
        for mode in PLAN_MODES {
            let plan = compute_auto_plan(&snap, mode).unwrap();
            let crossings: Vec<_> = plan
                .steps
                .iter()
                .filter(|s| s.area_id == "cr_a" && s.tile_index == 2)
                .map(|s| s.is_backtrack)
                .collect();
            assert_eq!(crossings, [false, true], "{mode:?}");
            assert_eq!(plan.turnaround_count, 1);
            assert_counts(&plan, 0, 1, 1, 0);
        }
    }
}

#[test]
fn bounty_counts_only_new_material_loot_and_does_not_charge_for_combat() {
    let mut snap = bounty_corridor();
    put_curio(&mut snap, "cr_a", 1, "ancestors_knapsack");
    snap.map.areas.get_mut("cr_a").unwrap().tiles[2].content = TileContent::Battle;
    put_curio(&mut snap, "cr_a", 3, "locked_strongbox");
    put_curio(&mut snap, "cr_a", 4, "sconce");
    put_curio(&mut snap, "rm_b", 0, "altar_of_light");
    let plan = compute_auto_plan(&snap, PlanMode::BountyRaid).unwrap();
    assert_eq!(plan.extra_battles, 0);
    assert_eq!(plan.waypoints.len(), 1);
    assert_eq!(plan.waypoints[0].tile_index, 1);

    put_curio(&mut snap, "cr_a", 3, "ancestors_knapsack");
    put_curio(&mut snap, "cr_a", 4, "heirloom_chest");
    let plan = compute_auto_plan(&snap, PlanMode::BountyRaid).unwrap();
    assert_eq!(plan.extra_battles, 1);
    assert_eq!(plan.waypoints.len(), 3);
    assert_eq!(plan.expected_loot.heirloom, 16.0);
    assert_eq!(plan.expected_loot.wealth, 10.0);

    snap.map.areas.get_mut("cr_a").unwrap().tiles[2].content = TileContent::Empty;
    let free = compute_auto_plan(&snap, PlanMode::BountyRaid).unwrap();
    assert_eq!(free.expected_loot, plan.expected_loot);
    assert_eq!(free.total_steps, plan.total_steps);
    assert_eq!(free.extra_battles, 0);
}

#[test]
fn bounty_requires_separate_loot_for_each_serial_battle() {
    let mut snap = bounty_corridor();
    snap.map.areas.get_mut("cr_a").unwrap().tiles[1].content = TileContent::Battle;
    put_curio(&mut snap, "rm_b", 0, "heirloom_chest");
    snap.map.areas.get_mut("rm_b").unwrap().tiles[0].content = TileContent::BattleAndTreasure;
    let plan = compute_auto_plan(&snap, PlanMode::BountyRaid).unwrap();
    assert_eq!((plan.battles, plan.total_steps), (0, 0));

    put_curio(&mut snap, "cr_a", 2, "ancestors_knapsack");
    assert_eq!(
        compute_auto_plan(&snap, PlanMode::BountyRaid)
            .unwrap()
            .battles,
        0
    );
    put_curio(&mut snap, "cr_a", 3, "ancestors_knapsack");
    let plan = compute_auto_plan(&snap, PlanMode::BountyRaid).unwrap();
    assert_eq!(plan.extra_battles, 2);
    assert_eq!(plan.waypoints.len(), 3);

    // Both quotas can also be met beyond the second battle.
    snap.map.areas.get_mut("rm_b").unwrap().tiles[0].content = TileContent::SecretTreasure;
    snap.map.areas.get_mut("cr_a").unwrap().tiles[0].content = TileContent::Battle;
    assert_eq!(
        compute_auto_plan(&snap, PlanMode::BountyRaid)
            .unwrap()
            .extra_battles,
        2
    );
}

#[test]
fn bounty_respects_actual_interactions_and_limited_supplies() {
    let mut snap = bounty_corridor();
    snap.map.areas.get_mut("cr_a").unwrap().tiles[1].content = TileContent::Battle;
    put_curio(&mut snap, "cr_a", 2, "dinner_cart");
    put_curio(&mut snap, "cr_a", 3, "alchemy_table");
    put_curio(&mut snap, "cr_a", 4, "altar_of_light");
    put_curio(&mut snap, "rm_b", 0, "suit_of_armor");
    assert_eq!(
        compute_auto_plan(&snap, PlanMode::BountyRaid)
            .unwrap()
            .extra_battles,
        1
    );
    snap.supplies.get_mut("medicinal_herbs").unwrap().amount = 1;
    assert_eq!(
        compute_auto_plan(&snap, PlanMode::BountyRaid)
            .unwrap()
            .extra_battles,
        0
    );

    put_curio(&mut snap, "cr_a", 2, "ancestors_knapsack");
    snap.supplies.remove("medicinal_herbs");
    assert_eq!(
        compute_auto_plan(&snap, PlanMode::BountyRaid)
            .unwrap()
            .extra_battles,
        0
    );
    snap.map.areas.get_mut("cr_a").unwrap().tiles[1].content = TileContent::Empty;
    let free = compute_auto_plan(&snap, PlanMode::BountyRaid).unwrap();
    assert_eq!(free.waypoints.len(), 1);
    assert_eq!(free.waypoints[0].tile_index, 2);
    assert!(free.supplies_needed.is_empty());
}

#[test]
fn bounty_room_loot_qualifies_even_on_a_long_detour_but_never_needs_a_shortcut() {
    let mut snap = bounty_corridor();
    let tiles = &mut snap.map.areas.get_mut("cr_a").unwrap().tiles;
    tiles[1].content = TileContent::Battle;
    tiles[2].content = TileContent::Obstacle;
    snap.supplies.remove("shovel");
    put_curio(&mut snap, "rm_b", 0, "heirloom_chest");
    let plan = compute_auto_plan(&snap, PlanMode::BountyRaid).unwrap();
    assert_eq!(plan.extra_battles, 1);
    assert_eq!(plan.obstacles, 1);
    assert_eq!(plan.expected_loot.heirloom, 16.0);

    let mut bypass = snap.map.areas["cr_a"].clone();
    bypass.id = "bypass".into();
    bypass.tiles[1].content = TileContent::Empty;
    bypass.tiles[3].content = TileContent::Obstacle;
    snap.map.areas.insert(bypass.id.clone(), bypass);
    let plan = compute_auto_plan(&snap, PlanMode::BountyRaid).unwrap();
    assert_eq!(plan.extra_battles, 0);
}

#[test]
fn bounty_cannot_spend_surplus_loot_on_a_different_branch() {
    let mut snap = bounty_corridor();
    snap.in_area = "rm_b".into();
    let demo = build_demo_expedition();
    for id in ["cr_d", "rm_e"] {
        snap.map.areas.insert(id.into(), demo.map.areas[id].clone());
    }
    // The branch towards rm_a provides three corridor pickups. The one towards
    // rm_e provides just one and cannot borrow the spare pickup from rm_a.
    snap.map.areas.get_mut("cr_a").unwrap().tiles[4].content = TileContent::Battle;
    for i in 1..=3 {
        put_curio(&mut snap, "cr_a", i, "ancestors_knapsack");
    }
    snap.map.areas.get_mut("cr_d").unwrap().tiles[1].content = TileContent::Battle;
    put_curio(&mut snap, "cr_d", 2, "ancestors_knapsack");
    let end = &mut snap.map.areas.get_mut("rm_e").unwrap().tiles[0];
    end.content = TileContent::EmptyRoom;
    end.curio = None;
    let plan = compute_auto_plan(&snap, PlanMode::BountyRaid).unwrap();
    assert_eq!(plan.extra_battles, 1);
    assert_eq!(plan.waypoints.len(), 3);
    assert!(plan.steps.iter().all(|s| s.area_id != "cr_d"));
}

#[test]
fn bounty_reserves_supplies_for_material_loot_and_obstacles() {
    let mut snap = bounty_corridor();
    snap.supplies.get_mut("medicinal_herbs").unwrap().amount = 1;
    put_curio(&mut snap, "cr_a", 1, "giant_fish_carcass");
    snap.map.areas.get_mut("cr_a").unwrap().tiles[2].content = TileContent::Battle;
    put_curio(&mut snap, "rm_b", 0, "dinner_cart");
    let plan = compute_auto_plan(&snap, PlanMode::BountyRaid).unwrap();
    assert_eq!(plan.extra_battles, 1);
    assert_eq!(plan.waypoints.len(), 1);
    assert_eq!(plan.waypoints[0].area_id, "rm_b");

    put_curio(&mut snap, "rm_b", 0, "shallow_grave");
    snap.map.areas.get_mut("cr_a").unwrap().tiles[3].content = TileContent::Obstacle;
    snap.supplies.get_mut("shovel").unwrap().amount = 1;
    assert_eq!(
        compute_auto_plan(&snap, PlanMode::BountyRaid)
            .unwrap()
            .extra_battles,
        0
    );
}

#[test]
fn bounty_large_map_keeps_all_guarded_loot_and_finishes_at_the_boss() {
    let mut snap = bounty_corridor();
    snap.quest_type = "kill_boss".into();
    snap.map.areas.get_mut("rm_b").unwrap().tiles[0].content = TileContent::BossBattle;
    let mut demo = build_demo_expedition();
    let mut branch = demo.map.areas["cr_d"].clone();
    branch.endpoints = None;
    put_curio(&mut demo, "cr_m", 3, "ancestors_knapsack");
    let mut pickup = demo.map.areas["cr_m"].tiles[3].clone();
    pickup.door_to = None;
    branch.tiles = vec![pickup; 18];
    for (i, tile) in branch.tiles.iter_mut().enumerate() {
        tile.index = i;
    }
    branch.tiles[0].door_to = Some("rm_a".into());
    branch.tiles[1].curio = None;
    branch.tiles[1].content = TileContent::Battle;
    snap.map.areas.insert(branch.id.clone(), branch);
    let plan = compute_auto_plan(&snap, PlanMode::BountyRaid).unwrap();
    assert!(plan.feasible);
    assert_eq!((plan.battles, plan.extra_battles), (2, 1));
    assert_eq!(plan.waypoints.len(), 18);
    assert_eq!(plan.waypoints.last().unwrap().area_id, "rm_b");
    assert_eq!(plan.steps.last().unwrap().area_id, "rm_b");
}

fn set_supply_stock(snap: &mut ExpeditionSnapshot, id: &str, name_zh: &str, amount: i32) {
    if amount <= 0 {
        snap.supplies.remove(id);
    } else {
        snap.supplies.insert(
            id.to_string(),
            dd_map_peeker::game::model::SupplyStack {
                id: id.to_string(),
                name_zh: name_zh.to_string(),
                amount,
            },
        );
    }
}

#[test]
fn supply_dp_prefers_a_key_for_strongboxes_and_saves_a_lone_shovel_for_a_grave() {
    let mut snap = bounty_corridor();
    snap.supplies.clear();
    set_supply_stock(&mut snap, "shovel", "铁铲", 1);
    put_curio(&mut snap, "cr_a", 1, "locked_strongbox");

    for (keys, supply, heirloom, wealth) in
        [(1, "skeleton_key", 3.31, 1.52), (0, "shovel", 1.47, 0.67)]
    {
        let mut strongbox = snap.clone();
        set_supply_stock(&mut strongbox, "skeleton_key", "万能钥匙", keys);
        let plan = compute_auto_plan(&strongbox, PlanMode::SafeMaxProfit).unwrap();
        assert_eq!(
            plan.waypoints[0].planned_curio_action,
            Some(PlannedCurioAction::Supply {
                supply_id: supply.into(),
            })
        );
        assert_eq!(plan.expected_loot.heirloom, heirloom);
        assert_eq!(plan.expected_loot.wealth, wealth);
        assert_eq!(plan.supplies_needed.len(), 1);
        assert_eq!(plan.supplies_needed[0].id, supply);
        assert_eq!(plan.supplies_needed[0].needed, 1);
    }

    put_curio(&mut snap, "cr_a", 3, "shallow_grave");
    let plan = compute_auto_plan(&snap, PlanMode::SafeMaxProfit).unwrap();
    assert_eq!(plan.waypoints.len(), 1);
    assert_eq!(plan.waypoints[0].tile_index, 3);
    assert_eq!(
        plan.waypoints[0].recommended_supply.as_deref(),
        Some("shovel")
    );
    assert_eq!(plan.expected_loot.heirloom, 4.8);
    assert_eq!(plan.expected_loot.wealth, 1.8);
}

#[test]
fn supply_dp_prioritizes_heirlooms_then_wealth_and_reassigns_multi_supply_curios() {
    // 1. Multi-supply DP reassignment:
    //    heirloom_chest (key / antivenom) + locked_display_cabinet (key / shovel)
    //    With key=1, antivenom=1, shovel=0:
    //    Giving the key to the chest would leave the cabinet unopened.
    //    Exact DP shifts heirloom_chest -> antivenom and cabinet -> key for higher total heirlooms & wealth!
    let mut snap = bounty_corridor();
    snap.supplies.clear();
    set_supply_stock(&mut snap, "skeleton_key", "万能钥匙", 1);
    set_supply_stock(&mut snap, "antivenom", "解毒剂", 1);
    put_curio(&mut snap, "cr_a", 2, "heirloom_chest");
    put_curio(&mut snap, "rm_b", 0, "locked_display_cabinet");

    let plan = compute_auto_plan(&snap, PlanMode::SafeMaxProfit).unwrap();
    let wp_chest = plan
        .waypoints
        .iter()
        .find(|w| w.area_id == "cr_a" && w.tile_index == 2)
        .unwrap();
    let wp_cab = plan.waypoints.iter().find(|w| w.area_id == "rm_b").unwrap();
    assert_eq!(wp_chest.recommended_supply.as_deref(), Some("antivenom"));
    assert_eq!(wp_cab.recommended_supply.as_deref(), Some("skeleton_key"));
    assert_eq!(
        plan.supplies_needed
            .iter()
            .map(|s| (s.id.as_str(), s.needed, s.in_stock))
            .collect::<Vec<_>>(),
        vec![("skeleton_key", 1, 1), ("antivenom", 1, 1)]
    );

    // 4 H + 4/3 A beats 3 H + 3 A. Save the key for the heirloom chest.
    let mut snap2 = bounty_corridor();
    snap2.supplies.clear();
    set_supply_stock(&mut snap2, "skeleton_key", "万能钥匙", 1);
    set_supply_stock(&mut snap2, "antivenom", "解毒剂", 1);
    set_supply_stock(&mut snap2, "shovel", "铁铲", 1);
    put_curio(&mut snap2, "cr_a", 2, "locked_strongbox");
    put_curio(&mut snap2, "rm_b", 0, "heirloom_chest");

    let plan2 = compute_auto_plan(&snap2, PlanMode::SafeMaxProfit).unwrap();
    assert_eq!(plan2.waypoints.len(), 2);
    assert_eq!(
        plan2.waypoints[0].recommended_supply.as_deref(),
        Some("shovel")
    );
    let wp_heir = plan2
        .waypoints
        .iter()
        .find(|w| w.area_id == "rm_b")
        .unwrap();
    assert_eq!(wp_heir.recommended_supply.as_deref(), Some("skeleton_key"));
    assert_eq!(
        plan2
            .supplies_needed
            .iter()
            .map(|s| (s.id.as_str(), s.needed))
            .collect::<Vec<_>>(),
        vec![("skeleton_key", 1), ("shovel", 1)]
    );

    // A shovel goes to the grave for heirlooms. Dog treats give no loot.
    let mut snap3 = bounty_corridor();
    snap3.supplies.clear();
    set_supply_stock(&mut snap3, "shovel", "铁铲", 1);
    set_supply_stock(&mut snap3, "dog_treats", "狗粮", 1);
    put_curio(&mut snap3, "cr_a", 2, "giant_oyster");
    put_curio(&mut snap3, "rm_b", 0, "shallow_grave");

    let plan3 = compute_auto_plan(&snap3, PlanMode::SafeMaxProfit).unwrap();
    assert_eq!(plan3.waypoints.len(), 1);
    let wp_grave = plan3
        .waypoints
        .iter()
        .find(|w| w.area_id == "rm_b")
        .unwrap();
    assert_eq!(wp_grave.recommended_supply.as_deref(), Some("shovel"));
    assert_eq!(plan3.supplies_needed.len(), 1);

    // 4. The later pile of bones (2 A) beats an earlier urn (3.8 wealth).
    let mut snap4 = bounty_corridor();
    snap4.supplies.clear();
    set_supply_stock(&mut snap4, "holy_water", "圣水", 1);
    put_curio(&mut snap4, "cr_a", 1, "holy_fountain");
    put_curio(&mut snap4, "cr_a", 3, "decorative_urn");
    put_curio(&mut snap4, "rm_b", 0, "pile_of_bones");

    let plan4 = compute_auto_plan(&snap4, PlanMode::SafeMaxProfit).unwrap();
    let bones = plan4
        .waypoints
        .iter()
        .find(|w| w.area_id == "rm_b")
        .unwrap();
    assert_eq!(bones.recommended_supply.as_deref(), Some("holy_water"));
    assert_eq!(bones.expected_loot.heirloom, 2.21);
    assert!(!plan4.waypoints.iter().any(|wp| wp.tile_index == 3));
    // Only the assigned holy water is part of the plan.
    let hw = plan4
        .supplies_needed
        .iter()
        .find(|s| s.id == "holy_water")
        .unwrap();
    assert_eq!((hw.needed, hw.in_stock), (1, 1));
}

#[test]
fn fastest_quest_shares_supplies_across_safe_pickups_without_changing_the_path() {
    let mut snap = bounty_corridor();
    snap.quest_type = "kill_boss".into();
    snap.map.areas.get_mut("rm_b").unwrap().tiles[0].content = TileContent::BossBattle;
    snap.map.areas.get_mut("cr_a").unwrap().tiles[4].content = TileContent::Obstacle;
    snap.supplies.clear();
    set_supply_stock(&mut snap, "shovel", "铁铲", 1);
    set_supply_stock(&mut snap, "skeleton_key", "万能钥匙", 1);
    set_supply_stock(&mut snap, "antivenom", "解毒剂", 1);
    let direct = compute_auto_plan(&snap, PlanMode::FastestQuest).unwrap();

    // Upgrading either of the first two chests with the key would leave
    // the strongbox unopened. The shovel is needed later for the obstacle.
    put_curio(&mut snap, "cr_a", 1, "cc_treasure_chest");
    put_curio(&mut snap, "cr_a", 2, "heirloom_chest");
    put_curio(&mut snap, "cr_a", 3, "locked_strongbox");
    let plan = compute_auto_plan(&snap, PlanMode::FastestQuest).unwrap();
    assert_eq!(plan.total_steps, direct.total_steps);
    assert_eq!(plan.battles, direct.battles);
    assert_eq!(plan.curios_collected, 3);
    assert_eq!(plan.waypoints.len(), 4);
    assert_eq!(plan.waypoints[3].kind, WaypointKind::Boss);
    assert_eq!(
        plan.waypoints[0].planned_curio_action,
        Some(PlannedCurioAction::Bare)
    );
    assert_eq!(
        plan.waypoints[..3]
            .iter()
            .map(|wp| (wp.tile_index, wp.recommended_supply.as_deref()))
            .collect::<Vec<_>>(),
        [(1, None), (2, Some("antivenom")), (3, Some("skeleton_key"))]
    );
    assert_eq!(
        plan.supplies_needed
            .iter()
            .map(|s| (s.id.as_str(), s.needed))
            .collect::<Vec<_>>(),
        [("skeleton_key", 1), ("shovel", 1), ("antivenom", 1)]
    );

    snap.supplies.remove("antivenom");
    let scarce = compute_auto_plan(&snap, PlanMode::FastestQuest).unwrap();
    assert_eq!(scarce.curios_collected, 2);
    assert_eq!(scarce.waypoints[1].tile_index, 2);
    assert_eq!(
        scarce.waypoints[1].recommended_supply.as_deref(),
        Some("skeleton_key")
    );
    assert!(!scarce.waypoints.iter().any(|wp| wp.tile_index == 3));
}

#[test]
fn fastest_quest_reports_path_interactive_supplies_and_expected_loot_categories() {
    let snap = build_demo_expedition();

    for mode in PLAN_MODES {
        let plan = compute_auto_plan(&snap, mode).unwrap();
        assert!(
            !plan.summary.contains('$'),
            "summary must never contain `$`: {}",
            plan.summary
        );
        assert!(!plan.summary.contains("额外夺宝战"));
        assert!(!plan.summary.contains("次走廊中途折返"));
        assert!(
            !plan.supplies_needed.iter().any(|s| s.id == "food"),
            "supplies_needed should list interactive props only, got {:?}",
            plan.supplies_needed
        );
        assert!(
            !plan.supplies_needed.is_empty(),
            "expected interactive prop demands on {mode:?}"
        );
        if plan.expected_loot.heirloom > 0.0 {
            assert!(plan.summary.contains("祖产 "));
        }
        if plan.expected_loot.wealth > 0.0 {
            assert!(plan.summary.contains("金币宝石 "));
        }
        assert!(!plan.summary.contains("食物 "));
        assert!(!plan.summary.contains("其他 "));
    }
}

#[test]
fn mixed_loot_tables_exclude_food_supplies_trinkets_and_blood() {
    for (id, supply, heirloom, wealth) in [
        ("trinket_chest", "skeleton_key", 9.1, 0.51),
        ("dinner_cart", "medicinal_herbs", 0.0, 0.9),
        ("makeshift_dining_table", "medicinal_herbs", 0.0, 0.6),
        ("giant_fish_carcass", "medicinal_herbs", 0.0, 2.8),
        ("knife_rack", "bandage", 0.0, 2.0),
        ("locked_sarcophagus", "shovel", 1.6, 1.5),
        ("cc_bone_pile", "bandage", 1.07, 0.49),
        ("cc_hive", "torch", 3.21, 1.47),
    ] {
        let mut snap = bounty_corridor();
        snap.supplies.clear();
        set_supply_stock(&mut snap, supply, supply, 1);
        put_curio(&mut snap, "cr_a", 1, id);
        let plan = compute_auto_plan(&snap, PlanMode::SafeMaxProfit).unwrap();
        assert_eq!(plan.expected_loot.heirloom, heirloom, "{id}");
        assert_eq!(plan.expected_loot.wealth, wealth, "{id}");
    }
}

#[test]
fn loot_uses_region_difficulty_and_actual_stack_sizes() {
    let mut snap = bounty_corridor();
    snap.supplies.clear();
    put_curio(&mut snap, "cr_a", 1, "heirloom_chest");
    set_supply_stock(&mut snap, "antivenom", "解毒剂", 1);
    for (region, difficulty, expected) in [
        ("crypts", 1, 7.88),  // 3 * 21/8
        ("warrens", 1, 7.13), // 3 * 19/8
        ("weald", 3, 12.0),
        ("cove", 5, 17.0),
        ("darkestdungeon", 6, 15.0),
    ] {
        snap.dungeon_id = region.into();
        snap.difficulty = difficulty;
        let plan = compute_auto_plan(&snap, PlanMode::SafeMaxProfit).unwrap();
        assert_eq!(
            plan.expected_loot.heirloom, expected,
            "{region} {difficulty}"
        );
        assert_eq!(plan.expected_loot.total(), expected);
    }

    snap.dungeon_id = "crypts".into();
    snap.difficulty = 3;
    let plan = compute_auto_plan(&snap, PlanMode::SafeMaxProfit).unwrap();
    assert_eq!(plan.expected_loot.heirloom, 12.0);
    set_supply_stock(&mut snap, "skeleton_key", "万能钥匙", 1);
    let plan = compute_auto_plan(&snap, PlanMode::SafeMaxProfit).unwrap();
    assert_eq!(plan.expected_loot.heirloom, 16.0);

    put_curio(&mut snap, "cr_a", 1, "locked_display_cabinet");
    let plan = compute_auto_plan(&snap, PlanMode::SafeMaxProfit).unwrap();
    assert_eq!(plan.expected_loot.heirloom, 4.8); // 3 CH * 2/5 * 4
    assert_eq!(plan.expected_loot.wealth, 3.8); // 3 CH * 3/5 + 2 B
}

#[test]
fn key_goes_to_heirlooms_before_secret_room_upgrade() {
    let mut snap = bounty_corridor();
    snap.supplies.clear();
    set_supply_stock(&mut snap, "skeleton_key", "万能钥匙", 1);
    put_curio(&mut snap, "cr_a", 1, "secret_stash");
    put_curio(&mut snap, "rm_b", 0, "heirloom_chest");
    let plan = compute_auto_plan(&snap, PlanMode::SafeMaxProfit).unwrap();
    assert_eq!(plan.expected_loot.heirloom, 16.0);
    assert_eq!(plan.expected_loot.wealth, 3.0);
    assert_eq!(plan.supplies_needed.len(), 1);
    assert_eq!(plan.supplies_needed[0].needed, 1);
    assert_eq!(
        plan.waypoints[0].planned_curio_action,
        Some(PlannedCurioAction::Bare)
    );
    assert_eq!(
        plan.waypoints[1].planned_curio_action,
        Some(PlannedCurioAction::Supply {
            supply_id: "skeleton_key".into()
        })
    );
}

#[test]
fn one_holy_water_does_not_justify_six_urn_detours() {
    let mut snap = bounty_corridor();
    snap.supplies.clear();
    set_supply_stock(&mut snap, "holy_water", "圣水", 1);
    for j in 0..3 {
        let mut branch = snap.map.areas["cr_a"].clone();
        let id = format!("branch_{j}");
        branch.id = id.clone();
        branch.endpoints = None;
        branch.tiles[5].door_to = None;
        snap.map.areas.insert(id.clone(), branch);
        for index in [1, 4] {
            put_curio(&mut snap, &id, index, "decorative_urn");
        }
    }
    for mode in [PlanMode::SafeMaxProfit, PlanMode::BountyRaid] {
        let plan = compute_auto_plan(&snap, mode).unwrap();
        assert_eq!(plan.total_steps, 2);
        assert_eq!(plan.waypoints.len(), 1);
        assert_eq!(plan.expected_loot.wealth, 3.8);
        assert_eq!(plan.supplies_needed[0].needed, 1);
        assert!(plan.warnings.is_empty());
    }
}

#[test]
fn shovel_reserved_for_obstacle_cancels_empty_detour() {
    let mut snap = bounty_corridor();
    snap.supplies.clear();
    set_supply_stock(&mut snap, "shovel", "铁铲", 1);
    snap.quest_type = "kill_boss".into();
    snap.map.areas.get_mut("rm_b").unwrap().tiles[0].content = TileContent::BossBattle;
    let mut side = snap.map.areas["cr_a"].clone();
    side.id = "side".into();
    side.endpoints = None;
    side.tiles[5].door_to = None;
    snap.map.areas.insert(side.id.clone(), side);
    put_curio(&mut snap, "side", 2, "shallow_grave");
    snap.map.areas.get_mut("cr_a").unwrap().tiles[3].content = TileContent::Obstacle;
    for mode in [PlanMode::SafeMaxProfit, PlanMode::BountyRaid] {
        let plan = compute_auto_plan(&snap, mode).unwrap();
        assert!(plan.steps.iter().all(|step| step.area_id != "side"));
        assert_eq!(plan.steps.last().unwrap().area_id, "rm_b");
        assert_eq!(plan.total_steps, 7);
        assert_eq!(plan.obstacles, 1);
        assert_eq!(plan.supplies_needed[0].needed, 1);
        assert!(plan.expected_loot.is_empty());
    }
}

#[test]
fn courtyard_uses_blood_overrides_and_only_valid_chest_interactions() {
    let mut snap = bounty_corridor();
    snap.dungeon_id = "courtyard".into();
    snap.supplies.clear();
    set_supply_stock(&mut snap, "shovel", "铁铲", 1);
    put_curio(&mut snap, "cr_a", 1, "cc_treasure_chest");
    put_curio(&mut snap, "rm_b", 0, "cc_bloodflower");
    let plan = compute_auto_plan(&snap, PlanMode::SafeMaxProfit).unwrap();
    let chest = &plan.waypoints[0];
    let flower = &plan.waypoints[1];
    assert!(chest.recommended_supply.is_none());
    assert_eq!(chest.expected_loot.wealth, 1.49); // 1 + 88/178
    assert_eq!(flower.recommended_supply.as_deref(), Some("shovel"));
    assert_eq!(flower.expected_loot.heirloom, 9.84); // (2 + 48/178) * 26/6
    assert_eq!(plan.expected_loot.heirloom, 11.0); // round after summing
    assert_eq!(plan.expected_loot.wealth, 1.99); // 1 + 2 * 88/178
}

mod hunger_routing {
    use super::*;
    use dd_map_peeker::game::hunger::HungerSimState;
    use dd_map_peeker::game::loader::recompute_stats_and_alerts;
    use dd_map_peeker::game::model::{HungerRiskStatus, TileHungerRisk};
    use dd_map_peeker::game::pathfinder::{RoutePlan, compute_route_for_snapshot};

    // Keep the demo doors and tile indices but remove incidental loot and hazards.
    fn empty_map(start: &str, areas: &[&str]) -> ExpeditionSnapshot {
        let mut snap = build_demo_expedition();
        snap.in_area = start.into();
        snap.retreat_room = Some(start.into());
        snap.map.areas.retain(|id, _| areas.contains(&id.as_str()));
        for area in snap.map.areas.values_mut() {
            for tile in &mut area.tiles {
                tile.content = if area.kind == AreaKind::Room {
                    TileContent::EmptyRoom
                } else {
                    TileContent::Empty
                };
                tile.curio = None;
                tile.encounter = None;
                tile.hunger_risk = None;
            }
        }
        snap
    }

    // A -- H1 -- B -------- C
    fn chain(buffer: i32) -> ExpeditionSnapshot {
        let mut snap = empty_map("rm_a", &["rm_a", "cr_a", "rm_b", "cr_b", "rm_c"]);
        snap.hunger_room_buffer = buffer;
        snap.map.areas.get_mut("cr_a").unwrap().tiles[1].content = TileContent::from_code(8);
        snap.map.areas.get_mut("rm_c").unwrap().tiles[0].content = TileContent::QuestRoom;
        recompute_stats_and_alerts(&mut snap);
        snap
    }

    fn assert_plan_hunger(plan: &AutoRoutePlan, checks: usize, passes: usize, shortage: bool) {
        assert!(plan.feasible, "{:?}: {}", plan.mode, plan.summary);
        assert_eq!(plan.hunger_checks, checks, "{:?}", plan.mode);
        assert_eq!(plan.buffered_hunger_passes, passes, "{:?}", plan.mode);
        let warning = plan.warnings.iter().find(|w| w.contains("饥饿"));
        assert_eq!(
            warning.is_some(),
            shortage,
            "{:?}: {:?}",
            plan.mode,
            plan.warnings
        );
        if let Some(warning) = warning {
            assert!(warning.contains(&format!("饥饿 ×{checks}")));
            assert!(warning.contains(&format!("需 {} ", checks * 4)));
        }
    }

    #[test]
    fn snapshot_routes_respect_signed_buffers_and_skip_the_standing_tile() {
        for (buffer, checks, passes) in [(2, 0, 1), (1, 0, 1), (0, 1, 0), (-1, 1, 0)] {
            let mut snap = chain(buffer);
            let route = compute_route_for_snapshot(&snap, "cr_a", Some(1)).unwrap();
            assert_eq!(
                (route.hunger_checks, route.buffered_hunger_passes),
                (checks, passes)
            );
            snap.in_area = "cr_a".into();
            snap.in_tile_index = Some(1);
            for (target, tile) in [("cr_a", Some(1)), ("rm_b", None)] {
                let route = compute_route_for_snapshot(&snap, target, tile).unwrap();
                assert_eq!((route.hunger_checks, route.buffered_hunger_passes), (0, 0));
            }
        }
    }

    // Replay actual route tiles to carry the party state between successive saves.
    fn walk_to(snap: &mut ExpeditionSnapshot, area: &str, tile: Option<usize>) -> RoutePlan {
        let route = compute_route_for_snapshot(snap, area, tile).unwrap();
        let mut state = HungerSimState::from_snapshot(snap);
        for pair in route.tiles.windows(2) {
            let next = &pair[1];
            let area = &snap.map.areas[&next.area_id];
            state.step(
                &pair[0].area_id,
                &area.id,
                area.kind == AreaKind::Room,
                area.tiles[next.tile_index].content,
            );
        }
        let end = route.tiles.last().unwrap();
        snap.in_area = end.area_id.clone();
        snap.in_tile_index = Some(end.tile_index);
        snap.hunger_room_buffer = state.buffer;
        snap.retreat_room = state.last_room;
        recompute_stats_and_alerts(snap);
        route
    }

    #[test]
    fn buffered_tile_fires_on_return_then_stays_on_map_and_rebuffers() {
        for initial in [2, 1] {
            let mut snap = chain(initial);
            let first = walk_to(&mut snap, "rm_c", None);
            assert_eq!((first.hunger_checks, first.buffered_hunger_passes), (0, 1));
            assert_eq!(first.areas, ["rm_a", "cr_a", "rm_b", "cr_b", "rm_c"]);
            assert_eq!(snap.hunger_room_buffer, initial - 2);
            assert!(snap.map.areas["cr_a"].tiles[1].is_active_hunger());

            let back = walk_to(&mut snap, "cr_a", Some(1));
            assert_eq!((back.hunger_checks, back.buffered_hunger_passes), (1, 0));
            assert_eq!(snap.hunger_room_buffer, 2);
            assert_eq!(snap.retreat_room.as_deref(), Some("rm_b"));
            let tile = &snap.map.areas["cr_a"].tiles[1];
            assert_eq!(tile.content, TileContent::HungerCheck);
            assert_eq!(
                tile.hunger_risk,
                Some(TileHungerRisk {
                    status: HungerRiskStatus::Buffered,
                    min_rooms_to_reach: 0,
                    buffer_on_arrival: 2,
                })
            );

            // B is the retreat room even though A is the default corridor origin.
            let turn = walk_to(&mut snap, "rm_b", None);
            assert_eq!((turn.hunger_checks, turn.buffered_hunger_passes), (0, 0));
            assert_eq!(snap.hunger_room_buffer, 2);
            let again = walk_to(&mut snap, "cr_a", Some(1));
            assert_eq!((again.hunger_checks, again.buffered_hunger_passes), (0, 1));
        }
    }

    #[test]
    fn all_modes_keep_the_shortcut_regardless_of_hunger_buffer_or_food() {
        let mut snap = bounty_corridor();
        snap.map.areas.get_mut("rm_b").unwrap().tiles[0].content = TileContent::QuestRoom;
        add_bypass(&mut snap, 1);
        for (content, buffer, food, checks, passes, shortage) in [
            (TileContent::Empty, 0, 0, 0, 0, false),
            (TileContent::HungerCheck, 0, 0, 1, 0, true),
            (TileContent::HungerCheck, 0, 4, 1, 0, false),
            (TileContent::HungerCheck, 2, 0, 0, 1, false),
        ] {
            snap.map.areas.get_mut("cr_a").unwrap().tiles[1].content = content;
            snap.hunger_room_buffer = buffer;
            set_supply_stock(&mut snap, "food", "食物", food);
            recompute_stats_and_alerts(&mut snap);
            for mode in PLAN_MODES {
                let plan = compute_auto_plan(&snap, mode).unwrap();
                assert_crossing(&plan, "cr_a", 7);
                assert_plan_hunger(&plan, checks, passes, shortage);
            }
        }
    }

    #[test]
    fn all_modes_warn_for_an_unavoidable_check_without_food() {
        let mut snap = chain(0);
        snap.supplies.remove("food");
        for mode in PLAN_MODES {
            let plan = compute_auto_plan(&snap, mode).unwrap();
            assert_eq!(plan.steps.last().unwrap().area_id, "rm_c");
            assert_plan_hunger(&plan, 1, 0, true);
        }
    }

    #[test]
    fn retreat_room_decides_whether_the_last_buffer_survives_a_corridor_start() {
        // Start past H1 and head into B, then cross H2 on the way to C.
        let mut snap = chain(1);
        snap.in_area = "cr_a".into();
        snap.in_tile_index = Some(3);
        snap.supplies.remove("food");
        snap.map.areas.get_mut("cr_b").unwrap().tiles[2].content = TileContent::HungerCheck;
        for (origin, rooms, buffer, checks, passes) in [("rm_a", 1, 0, 1, 0), ("rm_b", 0, 1, 0, 1)]
        {
            snap.retreat_room = Some(origin.into());
            recompute_stats_and_alerts(&mut snap);
            let risk = snap.map.areas["cr_b"].tiles[2].hunger_risk.unwrap();
            assert_eq!(risk.min_rooms_to_reach, rooms);
            assert_eq!(risk.buffer_on_arrival, buffer);
            let route = compute_route_for_snapshot(&snap, "rm_c", None).unwrap();
            assert_eq!(
                (route.hunger_checks, route.buffered_hunger_passes),
                (checks, passes)
            );
            for mode in PLAN_MODES {
                let plan = compute_auto_plan(&snap, mode).unwrap();
                assert_plan_hunger(&plan, checks, passes, checks > 0);
            }
        }
    }

    #[test]
    fn adjacent_checks_serialize_one_trigger_and_one_buffered_pass() {
        let mut snap = chain(0);
        snap.map.areas.get_mut("cr_a").unwrap().tiles[2].content = TileContent::HungerCheck;
        let route = compute_route_from_tile(&snap.map, "cr_a", Some(0), "cr_a", Some(2)).unwrap();
        let plan = compute_auto_plan(&snap, PlanMode::FastestQuest).unwrap();
        for json in [
            serde_json::to_value(route).unwrap(),
            serde_json::to_value(plan).unwrap(),
        ] {
            assert_eq!(json["hunger_checks"], 1);
            assert_eq!(json["buffered_hunger_passes"], 1);
        }

        snap.hunger_room_buffer = 2;
        recompute_stats_and_alerts(&mut snap);
        let json = serde_json::to_value(&snap).unwrap();
        assert_eq!(json["stats"]["buffered_hunger_checks"], 2);
        assert_eq!(
            json["map"]["areas"]["cr_a"]["tiles"][2]["hunger_risk"],
            serde_json::json!({
                "status": "buffered",
                "min_rooms_to_reach": 0,
                "buffer_on_arrival": 2
            })
        );
    }

    #[test]
    fn one_meal_covers_two_checks_separated_by_one_room() {
        let mut snap = chain(0);
        set_supply_stock(&mut snap, "food", "食物", 4);
        snap.map.areas.get_mut("cr_b").unwrap().tiles[2].content = TileContent::HungerCheck;
        recompute_stats_and_alerts(&mut snap);
        // Map risks are independent. On the path, H1 resets the buffer before B.
        assert_eq!(snap.stats.hunger_checks, 2);
        let route = compute_route_for_snapshot(&snap, "rm_c", None).unwrap();
        let legacy = compute_route(&snap.map, "rm_a", "rm_c").unwrap();
        for path in [route, legacy] {
            assert_eq!((path.hunger_checks, path.buffered_hunger_passes), (1, 1));
        }
        for mode in PLAN_MODES {
            let plan = compute_auto_plan(&snap, mode).unwrap();
            assert_eq!(plan.steps.last().unwrap().area_id, "rm_c");
            assert_plan_hunger(&plan, 1, 1, false);
        }
    }

    #[test]
    fn all_modes_keep_branch_order_when_a_check_fires_again_on_return() {
        // Visiting the shorter branch first triggers H again on the return.
        // F -- E -- H -- B -- C -- D -- J -- I
        let mut snap = empty_map(
            "rm_b",
            &[
                "rm_f", "cr_e", "rm_e", "cr_d", "rm_b", "cr_b", "rm_c", "cr_c", "rm_d", "cr_l",
                "rm_j", "cr_k", "rm_i",
            ],
        );
        for id in ["rm_f", "rm_i"] {
            snap.map.areas.get_mut(id).unwrap().tiles[0].content = TileContent::QuestRoom;
        }
        set_supply_stock(&mut snap, "food", "食物", 4);
        fn path(plan: &AutoRoutePlan) -> Vec<(&str, usize)> {
            plan.steps
                .iter()
                .map(|s| (s.area_id.as_str(), s.tile_index))
                .collect()
        }
        for mode in PLAN_MODES {
            snap.map.areas.get_mut("cr_d").unwrap().tiles[2].content = TileContent::Empty;
            snap.hunger_room_buffer = 0;
            recompute_stats_and_alerts(&mut snap);
            let baseline = compute_auto_plan(&snap, mode).unwrap();
            assert_plan_hunger(&baseline, 0, 0, false);
            assert_eq!(baseline.steps.last().unwrap().area_id, "rm_i");

            snap.map.areas.get_mut("cr_d").unwrap().tiles[2].content = TileContent::HungerCheck;
            for (buffer, checks, passes, shortage) in [(0, 2, 0, true), (2, 1, 1, false)] {
                snap.hunger_room_buffer = buffer;
                recompute_stats_and_alerts(&mut snap);
                let plan = compute_auto_plan(&snap, mode).unwrap();
                assert_eq!(path(&plan), path(&baseline), "{mode:?}, buffer {buffer}");
                assert_plan_hunger(&plan, checks, passes, shortage);
            }
        }
    }
}

mod routing_regressions {
    use super::*;
    use TileContent::{Battle, EmptyRoom, Obstacle, QuestRoom};

    // Only topology matters here. Corridor lengths exclude the room entry.
    fn dungeon(
        rooms: &[(&str, TileContent)],
        halls: &[(&str, &str, &str, usize)],
    ) -> ExpeditionSnapshot {
        let mut snap = bounty_corridor();
        snap.in_area = "S".into();
        snap.in_tile_index = None;
        snap.entrance_id = "S".into();
        snap.retreat_room = Some("S".into());
        snap.last_room_id = None;
        snap.supplies.clear();
        snap.map.coord_index.clear();
        let areas = &mut snap.map.areas;
        let mut start = areas.remove("rm_a").unwrap();
        let room = areas.remove("rm_b").unwrap();
        let hall = areas.remove("cr_a").unwrap();
        start.id = "S".into();
        areas.insert(start.id.clone(), start);
        for &(id, content) in rooms {
            let mut area = room.clone();
            area.id = id.into();
            area.tiles[0].content = content;
            areas.insert(id.into(), area);
        }
        for &(id, a, b, len) in halls {
            let mut area = hall.clone();
            area.id = id.into();
            area.endpoints = Some((a.into(), b.into()));
            area.tiles = vec![hall.tiles[2].clone(); len];
            for (i, tile) in area.tiles.iter_mut().enumerate() {
                tile.index = i;
                tile.key = format!("tile{i}");
            }
            areas.insert(id.into(), area);
        }
        snap
    }

    fn plan(snap: &ExpeditionSnapshot, mode: PlanMode) -> AutoRoutePlan {
        let route = compute_auto_plan(snap, mode).unwrap();
        assert!(route.feasible, "{mode:?}: {}", route.summary);
        route
    }

    fn hub_map(gate: TileContent) -> ExpeditionSnapshot {
        let mut snap = dungeon(
            &[("A", QuestRoom), ("B", QuestRoom), ("H", gate)],
            &[
                ("sa", "S", "A", 2),
                ("sb", "S", "B", 2),
                ("ab", "A", "B", 2),
                ("sh", "S", "H", 3),
                ("ha", "H", "A", 3),
                ("hb", "H", "B", 3),
            ],
        );
        for id in ["sa", "sb", "ab"] {
            snap.map.areas.get_mut(id).unwrap().tiles[1].content = gate;
        }
        snap
    }

    fn assert_shared_hub(route: &AutoRoutePlan) {
        // The direct triangle costs six steps and two distinct gates.
        // Either optimal tour takes four spokes but pays for H only once.
        let rooms: Vec<_> = route
            .steps
            .iter()
            .filter(|s| s.is_room)
            .map(|s| s.area_id.as_str())
            .collect();
        assert!(
            rooms == ["S", "H", "A", "H", "B"] || rooms == ["S", "H", "B", "H", "A"],
            "{rooms:?}"
        );
        assert_eq!(route.total_steps, 16);
        assert_eq!(route.waypoints.len(), 2);
        assert!(
            route
                .waypoints
                .iter()
                .all(|w| w.kind == WaypointKind::Quest)
        );
    }

    #[test]
    fn shared_battle_hub_beats_three_individually_shorter_edges() {
        let snap = hub_map(Battle);
        for mode in [PlanMode::FastestQuest, PlanMode::SafeMaxProfit] {
            let route = plan(&snap, mode);
            assert_eq!((route.battles, route.extra_battles), (1, 0));
            assert_shared_hub(&route);
        }
    }

    #[test]
    fn fastest_reuses_one_cleared_obstacle_at_every_shovel_stock() {
        let mut snap = hub_map(Obstacle);
        for stock in [0, 1, 5] {
            set_supply_stock(&mut snap, "shovel", "铁铲", stock);
            let route = plan(&snap, PlanMode::FastestQuest);
            assert_eq!((route.battles, route.obstacles), (0, 1));
            assert_shared_hub(&route);
            let shovel = route
                .supplies_needed
                .iter()
                .find(|s| s.id == "shovel")
                .unwrap();
            assert_eq!((shovel.needed, shovel.in_stock), (1, stock));
        }
    }

    #[test]
    fn safe_prices_the_second_obstacle_as_a_hand_dig() {
        let mut snap = dungeon(
            &[("A", QuestRoom)],
            &[("short", "S", "A", 9), ("long", "S", "A", 29)],
        );
        for pos in [2, 6] {
            snap.map.areas.get_mut("short").unwrap().tiles[pos].content = Obstacle;
        }
        // 10 * 4 + 35 + 200 > 30 * 4, whereas 10 * 4 + 2 * 35 < 30 * 4.
        for (stock, via, steps, obstacles) in [(1, "long", 30, 0), (2, "short", 10, 2)] {
            set_supply_stock(&mut snap, "shovel", "铁铲", stock);
            let route = plan(&snap, PlanMode::SafeMaxProfit);
            assert_eq!((route.total_steps, route.obstacles), (steps, obstacles));
            assert!(route.steps[1..steps].iter().all(|s| s.area_id == via));
            assert_eq!(route.steps[steps].area_id, "A");
        }
    }

    #[test]
    fn large_safe_route_spends_one_key_near_the_quest_skeleton() {
        let mut snap = dungeon(
            &[
                ("junction", EmptyRoom),
                ("goal", QuestRoom),
                ("near", EmptyRoom),
                ("far", EmptyRoom),
            ],
            &[
                ("main", "S", "junction", 17),
                ("finish", "junction", "goal", 2),
                ("spur", "junction", "near", 1),
                ("detour", "S", "far", 11),
            ],
        );
        // Thirteen free pickups plus two competing chests force the large-map solver.
        for i in 1..=13 {
            put_curio(&mut snap, "main", i, "sack");
        }
        // The strongbox is closer to S and worth 52 more routing points,
        // but its round trip adds 24 steps instead of four.
        put_curio(&mut snap, "far", 0, "locked_strongbox");
        put_curio(&mut snap, "near", 0, "locked_sarcophagus");
        set_supply_stock(&mut snap, "skeleton_key", "万能钥匙", 1);
        let route = plan(&snap, PlanMode::SafeMaxProfit);
        let keyed: Vec<_> = route
            .waypoints
            .iter()
            .filter(|w| w.recommended_supply.as_deref() == Some("skeleton_key"))
            .map(|w| w.area_id.as_str())
            .collect();
        assert_eq!(keyed, ["near"]);
        assert_eq!((route.total_steps, route.curios_collected), (25, 14));
        assert!(!route.steps.iter().any(|s| s.area_id == "detour"));
        assert_eq!(route.steps.last().unwrap().area_id, "goal");

        set_supply_stock(&mut snap, "skeleton_key", "万能钥匙", 2);
        let both = plan(&snap, PlanMode::SafeMaxProfit);
        assert_eq!((both.total_steps, both.curios_collected), (49, 15));
    }

    #[test]
    fn bounty_chooses_the_short_entrance_in_both_room_id_orders() {
        for (short, long) in [("A", "Z"), ("Z", "A")] {
            let mut snap = dungeon(
                &[(short, Battle), (long, Battle), ("loot", EmptyRoom)],
                &[
                    ("short_in", "S", short, 1),
                    ("short_out", short, "loot", 1),
                    ("long_in", "S", long, 4),
                    ("long_out", long, "loot", 4),
                ],
            );
            put_curio(&mut snap, "loot", 0, "crate");
            let route = plan(&snap, PlanMode::BountyRaid);
            assert_eq!(
                (route.battles, route.extra_battles, route.total_steps),
                (1, 1, 4)
            );
            let rooms: Vec<_> = route
                .steps
                .iter()
                .filter(|s| s.is_room)
                .map(|s| s.area_id.as_str())
                .collect();
            assert_eq!(rooms, ["S", short, "loot"]);
            assert_eq!(route.waypoints[0].area_id, "loot");
        }
    }

    #[test]
    fn bounty_reserves_one_key_for_each_independent_branch() {
        let mut snap = dungeon(
            &[("A1", EmptyRoom), ("A2", EmptyRoom), ("B", EmptyRoom)],
            &[
                ("left", "S", "A1", 3),
                ("extra", "A1", "A2", 1),
                ("right", "S", "B", 3),
            ],
        );
        for id in ["left", "right"] {
            snap.map.areas.get_mut(id).unwrap().tiles[1].content = Battle;
        }
        // Unconstrained allocation would buy both high-yield chests on A.
        // One room on each side pays the two independent two-unit quotas.
        for id in ["A1", "A2"] {
            put_curio(&mut snap, id, 0, "heirloom_chest");
        }
        put_curio(&mut snap, "B", 0, "locked_strongbox");
        set_supply_stock(&mut snap, "skeleton_key", "万能钥匙", 2);
        let route = plan(&snap, PlanMode::BountyRaid);
        assert_eq!((route.battles, route.extra_battles), (2, 2));
        assert_eq!(route.waypoints.len(), 2);
        assert!(
            route
                .waypoints
                .iter()
                .all(|w| w.recommended_supply.as_deref() == Some("skeleton_key"))
        );
        assert!(route.waypoints.iter().any(|w| w.area_id == "B"));
        assert!(
            route
                .waypoints
                .iter()
                .any(|w| matches!(w.area_id.as_str(), "A1" | "A2"))
        );
        assert_eq!(route.supplies_needed[0].needed, 2);
    }

    #[test]
    fn bounty_explore_independently_skips_far_safe_room_for_near_guarded_loot() {
        let mut snap = dungeon(
            &[
                ("V1", EmptyRoom),
                ("V2", EmptyRoom),
                ("V3", EmptyRoom),
                ("V4", EmptyRoom),
                ("V5", EmptyRoom),
                ("V6", EmptyRoom),
                ("V7", EmptyRoom),
                ("near", EmptyRoom),
                ("far", EmptyRoom),
            ],
            &[
                ("v1", "S", "V1", 1),
                ("v2", "V1", "V2", 1),
                ("v3", "V2", "V3", 1),
                ("v4", "V3", "V4", 1),
                ("v5", "V4", "V5", 1),
                ("v6", "V5", "V6", 1),
                ("v7", "V6", "V7", 1),
                ("c_near", "S", "near", 1),
                ("c_far", "S", "far", 12),
            ],
        );
        snap.quest_type = "explore".into();
        for id in ["near", "far"] {
            snap.map.areas.get_mut(id).unwrap().tiles[0].knowledge = Knowledge::Scouted;
        }
        put_curio(&mut snap, "near", 0, "heirloom_chest");
        snap.map.areas.get_mut("near").unwrap().tiles[0].content = TileContent::BattleAndTreasure;
        set_supply_stock(&mut snap, "skeleton_key", "万能钥匙", 1);

        // SafeMaxProfit avoids combat and walks to the distant empty safe room.
        let safe = plan(&snap, PlanMode::SafeMaxProfit);
        assert_eq!((safe.battles, safe.extra_battles), (0, 0));
        assert_eq!(safe.total_steps, 13);
        assert_eq!(safe.steps.last().unwrap().area_id, "far");
        assert!(!safe.steps.iter().any(|s| s.area_id == "near"));

        // BountyRaid independently raids the nearby guarded chest room, satisfying
        // both the 90% exploration target and the bounty quota while skipping `far`.
        let bounty = plan(&snap, PlanMode::BountyRaid);
        assert_eq!((bounty.battles, bounty.extra_battles), (1, 1));
        assert_eq!(bounty.total_steps, 2);
        assert_eq!(bounty.steps.last().unwrap().area_id, "near");
        assert!(
            !bounty
                .steps
                .iter()
                .any(|s| matches!(s.area_id.as_str(), "far" | "c_far"))
        );
        assert_eq!(bounty.curios_collected, 1);
        assert_eq!(bounty.expected_loot.heirloom, 16.0);
        assert_eq!(bounty.waypoints.len(), 1);
        assert_eq!(bounty.waypoints[0].area_id, "near");
        assert_eq!(bounty.waypoints[0].kind, WaypointKind::ExploreRoom);
        assert!(bounty.waypoints[0].has_battle);
        assert_eq!(
            bounty.waypoints[0].recommended_supply.as_deref(),
            Some("skeleton_key")
        );
    }

    #[test]
    fn bounty_independently_switches_minimum_hazard_set_for_richer_raid() {
        let mut snap = dungeon(
            &[
                ("R1", EmptyRoom),
                ("R2", EmptyRoom),
                ("Vault", EmptyRoom),
                ("Boss", TileContent::BossBattle),
            ],
            &[
                ("c1", "S", "R1", 3),
                ("c1b", "R1", "Boss", 2),
                ("c2", "S", "R2", 3),
                ("c2b", "R2", "Boss", 2),
                ("c_raid", "R2", "Vault", 3),
            ],
        );
        snap.quest_type = "kill_boss".into();
        for id in ["c1", "c2", "c_raid"] {
            snap.map.areas.get_mut(id).unwrap().tiles[1].content = Battle;
        }
        // One corridor pickup on M1 (worth only 1 bounty unit, not enough to pay
        // for c1[1] as an optional battle) makes SafeMaxProfit choose M1 = {c1[1], Boss}.
        // Behind M2 = {c2[1], Boss}, one optional battle guards a high-value heirloom chest.
        put_curio(&mut snap, "c1", 2, "crate");
        put_curio(&mut snap, "Vault", 0, "heirloom_chest");
        set_supply_stock(&mut snap, "skeleton_key", "万能钥匙", 1);

        let safe = plan(&snap, PlanMode::SafeMaxProfit);
        assert_boss_finish(&safe, "Boss");
        assert_eq!((safe.battles, safe.extra_battles), (2, 0));
        assert!(safe.steps.iter().any(|s| s.area_id == "R1"));
        assert!(!safe.steps.iter().any(|s| s.area_id == "R2"));
        assert!(!safe.steps.iter().any(|s| s.area_id == "Vault"));

        // BountyRaid independently evaluates M2 and raids Vault instead of being locked to M1.
        let bounty = plan(&snap, PlanMode::BountyRaid);
        assert_boss_finish(&bounty, "Boss");
        assert_eq!((bounty.battles, bounty.extra_battles), (3, 1));
        assert!(bounty.steps.iter().any(|s| s.area_id == "R2"));
        assert!(bounty.steps.iter().any(|s| s.area_id == "Vault"));
        assert!(!bounty.steps.iter().any(|s| s.area_id == "R1"));
        assert_eq!(bounty.expected_loot.heirloom, 16.0);
        assert!(
            bounty.expected_loot.total() > safe.expected_loot.total(),
            "bounty loot ({:?}) should beat safe loot ({:?})",
            bounty.expected_loot,
            safe.expected_loot
        );
        assert!(bounty.waypoints.iter().any(|w| {
            w.area_id == "Vault" && w.recommended_supply.as_deref() == Some("skeleton_key")
        }));
    }

    #[test]
    fn bounty_deduplicates_explore_room_overlapping_gated_bounty_stop() {
        let build_map = |near_len: usize, far_len: usize| {
            let mut snap = dungeon(
                &[
                    ("V1", EmptyRoom),
                    ("V2", EmptyRoom),
                    ("V3", EmptyRoom),
                    ("V4", EmptyRoom),
                    ("V5", EmptyRoom),
                    ("V6", EmptyRoom),
                    ("R_bounty", EmptyRoom),
                    ("R_near", EmptyRoom),
                    ("R_far", EmptyRoom),
                ],
                &[
                    ("v1", "S", "V1", 1),
                    ("v2", "V1", "V2", 1),
                    ("v3", "V2", "V3", 1),
                    ("v4", "V3", "V4", 1),
                    ("v5", "V4", "V5", 1),
                    ("v6", "V5", "V6", 1),
                    ("c_bounty", "S", "R_bounty", 1),
                    ("c_near", "S", "R_near", near_len),
                    ("c_far", "S", "R_far", far_len),
                ],
            );
            snap.quest_type = "explore".into();
            for id in ["R_bounty", "R_near", "R_far"] {
                snap.map.areas.get_mut(id).unwrap().tiles[0].knowledge = Knowledge::Scouted;
            }
            put_curio(&mut snap, "R_bounty", 0, "heirloom_chest");
            snap.map.areas.get_mut("R_bounty").unwrap().tiles[0].content =
                TileContent::BattleAndTreasure;
            set_supply_stock(&mut snap, "skeleton_key", "万能钥匙", 1);
            snap
        };

        // 1. Exact DP: 7 visited + 3 unvisited = 10 rooms, need 2 unvisited rooms.
        // R_bounty is both an explore candidate and a gated bounty room; visiting
        // R_bounty + R_near satisfies both constraints and skips R_far.
        let snap = build_map(2, 14);
        let safe = plan(&snap, PlanMode::SafeMaxProfit);
        assert_eq!((safe.battles, safe.extra_battles), (0, 0));
        assert!(safe.steps.iter().any(|s| s.area_id == "R_near"));
        assert!(safe.steps.iter().any(|s| s.area_id == "R_far"));
        assert!(!safe.steps.iter().any(|s| s.area_id == "R_bounty"));

        let bounty = plan(&snap, PlanMode::BountyRaid);
        assert_eq!((bounty.battles, bounty.extra_battles), (1, 1));
        assert_eq!(bounty.total_steps, 7);
        assert!(
            !bounty
                .steps
                .iter()
                .any(|s| matches!(s.area_id.as_str(), "R_far" | "c_far"))
        );
        let explore_stops: Vec<_> = bounty
            .waypoints
            .iter()
            .filter(|w| w.kind == WaypointKind::ExploreRoom)
            .map(|w| w.area_id.as_str())
            .collect();
        assert_eq!(explore_stops, ["R_bounty", "R_near"]);
        assert_eq!(bounty.curios_collected, 1);
        assert_eq!(bounty.expected_loot.heirloom, 16.0);

        // 2. Large-map heuristic (> EXACT_LIMIT stops): deduplication and joint
        // must + choice constraints still visit R_bounty + R_near and skip R_far.
        let mut large = build_map(15, 25);
        for i in 1..=14 {
            put_curio(&mut large, "c_near", i, "sack");
        }
        let bounty_large = plan(&large, PlanMode::BountyRaid);
        assert_eq!((bounty_large.battles, bounty_large.extra_battles), (1, 1));
        assert!(
            !bounty_large
                .steps
                .iter()
                .any(|s| matches!(s.area_id.as_str(), "R_far" | "c_far"))
        );
        let large_explore: Vec<_> = bounty_large
            .waypoints
            .iter()
            .filter(|w| w.kind == WaypointKind::ExploreRoom)
            .map(|w| w.area_id.as_str())
            .collect();
        assert_eq!(large_explore.len(), 2);
        assert!(large_explore.contains(&"R_bounty"));
        assert!(large_explore.contains(&"R_near"));
        assert_eq!(bounty_large.expected_loot.heirloom, 16.0);
    }

    #[test]
    fn sparse_indices_agree_on_standing_tile_pickup_and_quest() {
        let mut snap = dungeon(&[("A", EmptyRoom)], &[("hall", "S", "A", 4)]);
        let hall = snap.map.areas.get_mut("hall").unwrap();
        for (tile, index) in hall.tiles.iter_mut().zip([0, 2, 5, 7]) {
            tile.index = index;
            tile.key = format!("tile{index}");
        }
        put_curio(&mut snap, "hall", 2, "crate");
        put_curio(&mut snap, "hall", 3, "reliquary");
        snap.in_area = "hall".into();
        snap.in_tile_index = Some(2);
        let path = compute_route_from_tile(&snap.map, "hall", Some(2), "hall", Some(7)).unwrap();
        let indices: Vec<_> = path.tiles.iter().map(|t| t.tile_index).collect();
        assert_eq!(indices, [2, 5, 7]);
        for mode in PLAN_MODES {
            let route = plan(&snap, mode);
            assert_eq!(
                (route.start_area.as_str(), route.start_tile_index),
                ("hall", 2)
            );
            assert_eq!(
                route.steps.iter().map(|s| s.tile_index).collect::<Vec<_>>(),
                indices,
                "{mode:?}"
            );
            let stops: Vec<_> = route
                .waypoints
                .iter()
                .map(|w| (w.step_index, w.tile_index, w.kind))
                .collect();
            assert_eq!(
                stops,
                [(1, 5, WaypointKind::Curio), (2, 7, WaypointKind::Quest)],
                "{mode:?}"
            );
        }
    }
}
