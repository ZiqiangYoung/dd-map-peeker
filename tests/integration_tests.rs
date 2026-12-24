use std::time::Duration;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use tower::ServiceExt;

use dd_map_peeker::game::assets::AssetResolver;
use dd_map_peeker::game::demo::build_demo_expedition;
use dd_map_peeker::game::pathfinder::compute_route;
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
            .any(|a| a.message.contains("铲子短缺")),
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

    // 4. Map sprite endpoint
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
