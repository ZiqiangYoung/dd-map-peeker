use std::time::Duration;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use tower::ServiceExt;

use dd_map_peeker::dson::dd_hash_i32;
use dd_map_peeker::game::assets::AssetResolver;
use dd_map_peeker::game::catalog::{CURIO_DEFS, CurioRisk};
use dd_map_peeker::game::demo::{build_demo_expedition, build_demo_expedition_with_loc};
use dd_map_peeker::game::localization::GameLocalization;
use dd_map_peeker::game::mash::MashCatalog;
use dd_map_peeker::game::model::{AreaKind, CurioInfo, TileContent};
use dd_map_peeker::game::routing::{
    MapTopology, PartyPosition, PartyState, PlanFn, PlanMode, QuestGoal, TileRef,
    curio_loot::{CurioLoot, LootValue},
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

#[test]
fn plan_modes_dispatch_to_distinct_four_input_planners() {
    let snap = build_demo_expedition();
    let map = MapTopology::from_map(&snap.map);
    let quest = QuestGoal::from_snapshot(&snap);
    let position = PartyPosition::from_snapshot(&snap);
    let party = PartyState::from_snapshot(&snap);
    let modes = [
        PlanMode::FastestQuest,
        PlanMode::SafeMaxProfit,
        PlanMode::BountyRaid,
    ];
    for (i, mode) in modes.into_iter().enumerate() {
        assert_eq!(mode as usize, i);
        let plan: PlanFn = mode.planner();
        for other in &modes[..i] {
            debug_assert!(
                !std::ptr::fn_addr_eq(plan, other.planner()),
                "{mode:?} and {other:?} share a planner"
            );
        }
        let route = plan(&map, &quest, &position, &party)
            .unwrap_or_else(|| panic!("missing demo plan for {mode:?}"));
        let start = route.path.first().expect("nonempty route");
        assert_eq!((start.area_id.as_str(), start.tile_index), ("rm_b", 0));
    }
}

#[test]
fn map_topology_connects_corridors_endpoints_and_secret_doors() {
    let mut snap = build_demo_expedition();
    // Exercise endpoint links independently of the duplicate doorway links.
    let corridor = snap.map.areas.get_mut("cr_i").unwrap();
    corridor.tiles.first_mut().unwrap().door_to = None;
    corridor.tiles.last_mut().unwrap().door_to = None;
    let map = MapTopology::from_map(&snap.map);
    assert_eq!(map.adj.len(), map.nodes.len());
    for (i, neighbors) in map.adj.iter().enumerate() {
        assert!(neighbors.windows(2).all(|pair| pair[0] < pair[1]));
        for &j in neighbors {
            assert_ne!(i, j);
            assert!(map.adj[j].contains(&i), "missing reverse edge {j} -> {i}");
        }
    }

    let node = |area: &str, index| {
        map.nodes
            .iter()
            .position(|n| n.tile.area_id == area && n.tile.tile_index == index)
            .unwrap_or_else(|| panic!("missing {area}[{index}]"))
    };
    let hall = |i| node("cr_i", i);
    assert!(map.adj[hall(0)].contains(&node("rm_c", 0)));
    for i in 0..5 {
        assert!(map.adj[hall(i)].contains(&hall(i + 1)));
    }
    assert!(map.adj[hall(5)].contains(&node("rm_i", 0)));
    assert_eq!(map.adj[node("sec0", 0)], [hall(3)]);
}

#[test]
fn map_nodes_preserve_room_flags_curios_and_encounters() {
    let snap = build_demo_expedition();
    let map = MapTopology::from_map(&snap.map);
    for area in snap.map.areas.values() {
        for tile in &area.tiles {
            let node = map
                .nodes
                .iter()
                .find(|n| n.tile.area_id == area.id && n.tile.tile_index == tile.index)
                .unwrap();
            assert_eq!(node.is_room, area.kind == AreaKind::Room);
            assert_eq!(node.is_secret, area.is_secret);
            assert_eq!(node.is_entrance, area.is_entrance);
            let curio = tile.curio.as_ref();
            assert_eq!(node.curio_id.as_ref(), curio.and_then(|c| c.id.as_ref()));
            assert_eq!(node.curio_is_quest, curio.is_some_and(|c| c.is_quest));
            let monsters = tile
                .encounter
                .as_ref()
                .map_or(&[][..], |e| e.monster_ids.as_slice());
            assert_eq!(node.encounter_monster_ids, monsters);
        }
    }
}

#[test]
fn quest_goal_preserves_expedition_parameters() {
    let snap = build_demo_expedition();
    let quest = QuestGoal::from_snapshot(&snap);
    assert_eq!(quest.dungeon_id, snap.dungeon_id);
    assert_eq!(quest.difficulty, snap.difficulty);
    assert_eq!(quest.length, snap.length);
    assert_eq!(quest.quest_type, snap.quest_type);
    assert_eq!(quest.goal_ids, snap.goal_ids);
}

#[test]
fn party_position_resolves_sparse_indices_and_falls_back_to_the_entrance() {
    let mut snap = build_demo_expedition();
    let tile = |area: &str, tile_index| {
        Some(TileRef {
            area_id: area.into(),
            tile_index,
        })
    };
    let start = PartyPosition::from_snapshot(&snap);
    assert_eq!(start.current, tile("rm_b", 0));
    assert_eq!(start.entrance_id, snap.entrance_id);
    assert_eq!(start.retreat_room, snap.retreat_room);

    snap.in_area = "cr_b".into();
    snap.in_tile_index = None;
    snap.last_room_id = Some("rm_c".into());
    let corridor = snap.map.areas.get_mut("cr_b").unwrap();
    corridor.reversed = true;
    for (i, t) in corridor.tiles.iter_mut().enumerate() {
        t.index = 100 + 3 * i;
    }
    let entry = PartyPosition::from_snapshot(&snap);
    assert_eq!(entry.current, tile("cr_b", 115));
    assert_eq!(entry.last_room_id, snap.last_room_id);
    snap.in_tile_index = Some(106);
    assert_eq!(
        PartyPosition::from_snapshot(&snap).current,
        tile("cr_b", 106)
    );

    let entrance = tile(&snap.entrance_id, 0);
    snap.map.areas.get_mut("cr_b").unwrap().tiles.clear();
    assert_eq!(PartyPosition::from_snapshot(&snap).current, entrance);
    snap.in_area = "missing".into();
    assert_eq!(PartyPosition::from_snapshot(&snap).current, entrance);
}

#[test]
fn party_state_preserves_inventory_battle_status_and_hero_vitals() {
    let mut snap = build_demo_expedition();
    snap.in_battle = true;
    let party = PartyState::from_snapshot(&snap);
    assert_eq!(party.supplies.len(), snap.supplies.len());
    for (id, stack) in &snap.supplies {
        assert_eq!(party.supplies[id], stack.amount);
    }
    assert_eq!(party.loot_slots, snap.extra_loot.len());
    assert!(party.in_battle);
    assert_eq!(party.heroes.len(), snap.party.len());
    for (vitals, hero) in party.heroes.iter().zip(&snap.party) {
        assert_eq!(vitals.class_id, hero.class_id);
        assert_eq!(vitals.hp, hero.hp);
        assert_eq!(vitals.max_hp, hero.max_hp);
        assert_eq!(vitals.stress, hero.stress);
    }
}

#[test]
fn route_plan_serializes_path_and_tagged_actions() {
    use dd_map_peeker::game::routing::{RoutePlan, TileAction};
    use serde_json::json;

    let tile = TileRef {
        area_id: "cr_b".into(),
        tile_index: 3,
    };
    let expected_tile = json!({"area_id": "cr_b", "tile_index": 3});
    for supply in [None, Some("holy_water")] {
        let plan = RoutePlan {
            path: vec![tile.clone()],
            actions: vec![
                TileAction::Objective { tile: tile.clone() },
                TileAction::Curio {
                    tile: tile.clone(),
                    supply: supply.map(str::to_owned),
                },
            ],
        };
        assert_eq!(
            serde_json::to_value(plan).unwrap(),
            json!({
                "path": [expected_tile],
                "actions": [
                    {"kind": "objective", "tile": expected_tile},
                    {"kind": "curio", "tile": expected_tile, "supply": supply}
                ]
            })
        );
    }
}

#[tokio::test]
async fn web_router_serves_frontend_state_plan_and_assets() {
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
    assert!(!html.contains(r#"id="inspectRoute""#));
    for mode in ["fastest_quest", "safe_max_profit", "bounty_raid"] {
        assert!(html.contains(&format!(r#"data-plan-option="{mode}""#)));
    }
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
    assert!(js.contains("isBossTile"));
    assert!(!js.contains("/api/route"));
    for marker in [
        "/api/plan?mode=",
        "plan.path",
        "plan.actions",
        "plan-highlighted",
    ] {
        assert!(js.contains(marker), "missing plan marker: {marker}");
    }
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
    assert!(css.contains(".plan-highlighted"));
    assert!(!css.contains(".inspect-route"));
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

    // 3. Plan queries validate the mode and dispatch to the selected planner.
    for (uri, expected) in [
        ("/api/route", StatusCode::NOT_FOUND),
        ("/api/route?to=sec0", StatusCode::NOT_FOUND),
        ("/api/plan?mode=fastest_quest", StatusCode::OK),
        ("/api/plan?mode=safe_max_profit", StatusCode::OK),
        ("/api/plan?mode=bounty_raid", StatusCode::OK),
        ("/api/plan", StatusCode::BAD_REQUEST),
        ("/api/plan?mode=unknown", StatusCode::BAD_REQUEST),
    ] {
        let resp = app
            .clone()
            .oneshot(Request::builder().uri(uri).body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(resp.status(), expected, "{uri}");
    }

    // 4. Map sprite & atmospheric background endpoints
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

    // 5. Reject path traversal on assets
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

struct DemoMetrics {
    rooms: usize,
    hazards: usize,
    loot: LootValue,
}

async fn check_demo_plan(app: axum::Router, mode: PlanMode) -> DemoMetrics {
    use std::collections::{BTreeMap, BTreeSet};

    use dd_map_peeker::game::catalog::{OutcomeTone, curio_tactic_by_id};
    use dd_map_peeker::game::routing::TileAction;

    let snap = build_demo_expedition();
    let map = MapTopology::from_map(&snap.map);
    let quest = QuestGoal::from_snapshot(&snap);
    let position = PartyPosition::from_snapshot(&snap);
    let party = PartyState::from_snapshot(&snap);
    let loot = CurioLoot::new(&map, &quest, &party);
    assert_eq!(map.nodes.len(), 89);

    let uri = match mode {
        PlanMode::FastestQuest => "/api/plan?mode=fastest_quest",
        PlanMode::SafeMaxProfit => "/api/plan?mode=safe_max_profit",
        PlanMode::BountyRaid => "/api/plan?mode=bounty_raid",
    };
    let request = Request::get(uri).body(Body::empty()).unwrap();
    let response = app.oneshot(request);
    tokio::pin!(response);
    if mode == PlanMode::BountyRaid {
        // The CPU-bound solve must yield to the single-threaded runtime.
        std::future::poll_fn(|cx| {
            assert!(response.as_mut().poll(cx).is_pending());
            std::task::Poll::Ready(())
        })
        .await;
    }
    let direct = tokio::task::spawn_blocking(move || {
        let plan = mode.planner()(&map, &quest, &position, &party).unwrap();
        (plan, map, party)
    });
    let (result, response) = tokio::join!(direct, response);
    let (plan, map, party) = result.unwrap();
    let response = response.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let body = axum::body::to_bytes(response.into_body(), 128 * 1024)
        .await
        .unwrap();
    assert_eq!(
        body.as_ref(),
        serde_json::to_vec(&plan).unwrap(),
        "{mode:?}"
    );

    let index = |tile: &TileRef| map.nodes.iter().position(|n| &n.tile == tile).unwrap();
    let path: Vec<_> = plan.path.iter().map(index).collect();
    assert_eq!(
        plan.path[0],
        TileRef {
            area_id: "rm_b".into(),
            tile_index: 0
        }
    );
    for pair in path.windows(2) {
        assert!(map.adj[pair[0]].contains(&pair[1]), "invalid edge {pair:?}");
    }

    let room_visits = path[1..].iter().filter(|&&i| map.nodes[i].is_room).count();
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
        let n = &map.nodes[i];
        rooms += usize::from(n.is_room);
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
    let mut remaining = party.supplies;
    let mut total = LootValue::default();
    let mut last_step = 0;
    for action in &plan.actions {
        let tile = match action {
            TileAction::Objective { tile } => {
                assert!(objectives.insert((tile.area_id.as_str(), tile.tile_index)));
                tile
            }
            TileAction::Curio { tile, supply } => {
                let i = index(tile);
                assert!(curios.insert(i), "duplicate curio {tile:?}");
                let node = &map.nodes[i];
                let option = loot
                    .options(node)
                    .iter()
                    .find(|o| o.supply == supply.as_deref())
                    .unwrap_or_else(|| panic!("invalid interaction {action:?} for {mode:?}"));
                total = total + option.value;
                let def = curio_tactic_by_id(node.curio_id.as_deref().unwrap()).unwrap();
                let row = def
                    .interactions
                    .iter()
                    .find(|r| r.trigger_label.is_none() && r.supply_id == supply.as_deref())
                    .unwrap();
                for outcome in row.outcomes {
                    assert_ne!(outcome.tone, OutcomeTone::Negative);
                    assert!(!outcome.text.contains("特质"));
                }
                if let Some(id) = supply {
                    let stock = remaining.get_mut(id).expect("carried supply");
                    assert!(*stock > 0, "exhausted {id}");
                    *stock -= 1;
                    if id == "skeleton_key" {
                        keys.insert((tile.area_id.as_str(), tile.tile_index));
                    }
                }
                tile
            }
        };
        let step = first_visit[&index(tile)];
        assert!(step >= last_step, "actions out of first-visit order");
        last_step = step;
    }
    assert_eq!(
        objectives,
        BTreeSet::from([("rm_d", 0), ("rm_g", 0), ("cr_e", 4)])
    );
    assert_eq!(plan.actions.len(), objectives.len() + curios.len());
    let hand_digs = obstacles.saturating_sub(remaining["shovel"] as usize);
    assert_eq!(hand_digs, 0, "{mode:?}");
    let actual = (path.len() - 1, rooms, battles, curios.len());
    match mode {
        PlanMode::FastestQuest => {
            assert_eq!(actual, (39, 5, 4, 4));
            assert_eq!(room_visits, 6);
            assert!(!path[1..].contains(&path[0]), "reentered rm_b");
            assert!(
                !plan
                    .path
                    .iter()
                    .any(|t| t.area_id == "cr_h" && t.tile_index == 2)
            );
            assert!(keys.is_empty());
        }
        PlanMode::SafeMaxProfit => {
            assert_eq!(actual, (67, 7, 4, 7));
            assert_eq!(keys, BTreeSet::from([("cr_j", 3), ("sec0", 0)]));
        }
        PlanMode::BountyRaid => {
            assert_eq!(actual, (67, 8, 5, 8));
            assert_eq!(keys, BTreeSet::from([("rm_e", 0), ("cr_j", 3)]));
        }
    }
    DemoMetrics {
        rooms,
        hazards: battles + traps,
        loot: total,
    }
}

#[tokio::test]
async fn demo_plans_match_http_and_trade_rooms_and_hazards_for_loot() {
    let state = WebAppState::new(
        None,
        true,
        Duration::from_secs(1),
        AssetResolver::discover(None),
    );
    let app = build_router(state);
    let fastest = check_demo_plan(app.clone(), PlanMode::FastestQuest).await;
    let safe = check_demo_plan(app.clone(), PlanMode::SafeMaxProfit).await;
    let bounty = check_demo_plan(app, PlanMode::BountyRaid).await;
    assert!(fastest.rooms < safe.rooms && safe.rooms < bounty.rooms);
    assert_eq!(fastest.hazards, safe.hazards);
    assert!(safe.hazards < bounty.hazards);
    assert!(fastest.loot < safe.loot && safe.loot < bounty.loot);
}
