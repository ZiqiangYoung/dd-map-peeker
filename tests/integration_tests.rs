use std::path::PathBuf;

use ratatui::Terminal;
use ratatui::backend::TestBackend;

use dd_map_peeker::game::demo::build_demo_expedition;
use dd_map_peeker::game::pathfinder::compute_route;
use dd_map_peeker::ui::app::{AppState, ModalOverlay, RightTab, ViewStatus};
use dd_map_peeker::ui::widgets::draw_ui;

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
    assert_eq!(route.corridor_tiles, 8); // cr_b (4) + cr_i (4)
    assert_eq!(route.battles, 2); // cr_b battle + rm_c battle
    assert_eq!(route.traps, 1); // cr_b trap
    assert_eq!(route.hunger_checks, 1); // cr_i hunger check
    assert!(!route.highlighted_coords.is_empty());
}

#[test]
fn tui_renders_all_views_and_modals_without_panic() {
    let snap = build_demo_expedition();
    let mut app = AppState::new(ViewStatus::Active(Box::new(snap)), None, false);

    // Wide terminal (120x38) across all 4 right-panel tabs
    for tab in RightTab::ALL {
        app.tab = tab;
        let backend = TestBackend::new(120, 38);
        let mut terminal = Terminal::new(backend).unwrap();
        terminal.draw(|f| draw_ui(f, &mut app)).unwrap();
        let buffer = terminal.backend().buffer();
        let rendered: String = buffer
            .content()
            .iter()
            .map(|c| c.symbol())
            .collect();
        assert!(rendered.contains("DARKEST DUNGEON PEEKER"));
    }

    // Compact terminal (72x24) stacked layout + ASCII mode
    app.ascii = true;
    let backend = TestBackend::new(72, 24);
    let mut terminal = Terminal::new(backend).unwrap();
    terminal.draw(|f| draw_ui(f, &mut app)).unwrap();

    // Help modal
    app.overlay = Some(ModalOverlay::Help);
    terminal.draw(|f| draw_ui(f, &mut app)).unwrap();

    // Profile picker modal
    app.open_profile_picker();
    terminal.draw(|f| draw_ui(f, &mut app)).unwrap();

    // Hamlet standby screen
    let mut town_app = AppState::new(ViewStatus::InTown(PathBuf::from("/tmp/profile_0")), None, false);
    let backend = TestBackend::new(100, 30);
    let mut terminal = Terminal::new(backend).unwrap();
    terminal.draw(|f| draw_ui(f, &mut town_app)).unwrap();
    let content: String = terminal
        .backend()
        .buffer()
        .content()
        .iter()
        .map(|c| c.symbol())
        .collect();
    assert!(content.contains("HAMLET STANDBY"));
}
