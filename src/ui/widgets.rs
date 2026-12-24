use std::collections::BTreeMap;

use ratatui::Frame;
use ratatui::layout::{Alignment, Constraint, Direction, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{
    Block, BorderType, Borders, Clear, Padding, Paragraph, Tabs, Wrap,
};

use crate::game::catalog::{HAMLET_QUOTES, ancestor_quote, supply_icon, supply_name};
use crate::game::model::{
    AreaKind, ExpeditionSnapshot, Knowledge, ObjectiveCategory, TileContent,
};
use crate::ui::app::{AppState, ModalOverlay, RightTab, ViewStatus};
use crate::ui::map_canvas::render_map_canvas;
use crate::ui::theme::{Glyphs, Theme};

pub fn draw_ui(f: &mut Frame, app: &mut AppState) {
    let area = f.area();
    let g = Glyphs::for_mode(app.ascii);

    // Paint deep obsidian void backdrop
    f.render_widget(
        Block::default().style(Style::default().bg(Theme::BG_VOID)),
        area,
    );

    match &app.status {
        ViewStatus::Active(_) => draw_expedition_screen(f, app, area, g),
        ViewStatus::InTown(dir) => draw_hamlet_standby(f, dir.display().to_string(), app.tick, g, area),
        ViewStatus::Loading(dir) => {
            draw_loading_screen(f, dir.display().to_string(), app.tick, g, area)
        }
        ViewStatus::Error(msg) => draw_error_screen(f, msg, g, area),
    }

    if let Some(overlay) = &app.overlay {
        match overlay {
            ModalOverlay::Help => draw_help_modal(f, area, g),
            ModalOverlay::ProfilePicker { profiles, selected } => {
                draw_profile_picker_modal(f, area, profiles, *selected, g);
            }
        }
    }
}

fn draw_expedition_screen(f: &mut Frame, app: &mut AppState, area: Rect, g: Glyphs) {
    let snap = app.snapshot().unwrap().clone();
    let has_alerts = !snap.alerts.is_empty();

    let header_h = if has_alerts { 4 } else { 3 };
    let root_chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(header_h),
            Constraint::Min(10),
            Constraint::Length(2),
        ])
        .split(area);

    draw_header(f, root_chunks[0], &snap, app, g);

    // Responsive split: side-by-side when wide enough, stacked on narrow terminals
    let (map_rect, side_rect) = if root_chunks[1].width >= 88 {
        let cols = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([Constraint::Percentage(58), Constraint::Percentage(42)])
            .split(root_chunks[1]);
        (cols[0], cols[1])
    } else {
        let rows = Layout::default()
            .direction(Direction::Vertical)
            .constraints([Constraint::Percentage(55), Constraint::Percentage(45)])
            .split(root_chunks[1]);
        (rows[0], rows[1])
    };

    draw_map_panel(f, map_rect, &snap, app, g);
    draw_side_panel(f, side_rect, &snap, app, g);
    draw_footer(f, root_chunks[2], &snap, app, g);
}

fn draw_header(f: &mut Frame, area: Rect, snap: &ExpeditionSnapshot, app: &AppState, g: Glyphs) {
    let torch_band = snap.torch_band();
    let torch_color = Theme::torch_color(torch_band);

    let live_badge = if snap.is_demo {
        Span::styled(
            " ◈ DEMO 演示模式 ",
            Style::default()
                .fg(Theme::BG_VOID)
                .bg(Theme::AMETHYST)
                .add_modifier(Modifier::BOLD),
        )
    } else if app.recently_synced() {
        Span::styled(
            " ✦ 存档已同步 ",
            Style::default()
                .fg(Theme::BG_VOID)
                .bg(Theme::EMERALD)
                .add_modifier(Modifier::BOLD),
        )
    } else {
        let dot = if (app.tick / 3).is_multiple_of(2) {
            "●"
        } else {
            "○"
        };
        Span::styled(
            format!(" {dot} LIVE 只读监听 "),
            Style::default()
                .fg(Theme::EMERALD)
                .bg(Theme::EMERALD_BG)
                .add_modifier(Modifier::BOLD),
        )
    };

    let line1 = Line::from(vec![
        Span::styled(
            format!(" {} DARKEST DUNGEON PEEKER ", g.crown),
            Style::default()
                .fg(Theme::GOLD)
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled("│ ", Style::default().fg(Theme::BORDER_MUTED)),
        Span::styled(
            &snap.dungeon_name,
            Style::default()
                .fg(Theme::CYAN)
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled(" · ", Theme::muted()),
        Span::styled(&snap.difficulty_name, Theme::text()),
        Span::styled(" · ", Theme::muted()),
        Span::styled(&snap.length_name, Theme::text()),
        Span::raw("  "),
        live_badge,
    ]);

    // Torchlight visual gauge
    let torch_pct = (snap.torchlight.clamp(0.0, 100.0) / 100.0 * 14.0).round() as usize;
    let flame_fill = if app.ascii { "#" } else { "█" };
    let flame_empty = if app.ascii { "-" } else { "░" };
    let torch_bar = format!(
        "{}{}",
        flame_fill.repeat(torch_pct),
        flame_empty.repeat(14usize.saturating_sub(torch_pct))
    );

    let goals = if snap.goal_ids.is_empty() {
        String::new()
    } else {
        format!(" ({})", snap.goal_ids.join(", "))
    };
    let total_battles = snap.stats.room_battles + snap.stats.corridor_battles;

    let line2 = Line::from(vec![
        Span::styled(" 火把 ", Theme::muted()),
        Span::styled(
            format!("{:>3.0}", snap.torchlight),
            Style::default()
                .fg(torch_color)
                .add_modifier(Modifier::BOLD),
        ),
        Span::raw(" "),
        Span::styled(torch_bar, Style::default().fg(torch_color)),
        Span::styled(
            format!(" {} ", torch_band.label_zh()),
            Style::default().fg(torch_color),
        ),
        Span::styled("│ ", Style::default().fg(Theme::BORDER_MUTED)),
        Span::styled("任务: ", Theme::muted()),
        Span::styled(
            format!("{}{}", snap.quest_type_name, goals),
            Style::default()
                .fg(Theme::GOLD)
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled(" │ ", Style::default().fg(Theme::BORDER_MUTED)),
        Span::styled(
            format!(
                "探索 {}/{} 房",
                snap.stats.visited_rooms, snap.stats.total_rooms
            ),
            Style::default().fg(Theme::PARCHMENT),
        ),
        Span::styled(" │ ", Style::default().fg(Theme::BORDER_MUTED)),
        Span::styled(
            format!("{} {total_battles}战 ", g.battle),
            Style::default().fg(Theme::CRIMSON),
        ),
        Span::styled(
            format!("{} {}障 ", g.obstacle, snap.stats.obstacles),
            Style::default().fg(Theme::AMBER),
        ),
        Span::styled(
            format!("{} {}陷 ", g.trap, snap.stats.traps),
            Style::default().fg(Theme::GOLD),
        ),
        Span::styled(
            format!("{} {}饥", g.hunger, snap.stats.hunger_checks),
            Style::default().fg(Theme::COBALT),
        ),
    ]);

    let mut lines = vec![line1, line2];
    if let Some(alert) = snap.alerts.first() {
        let col = Theme::alert_color(alert.severity);
        let more = if snap.alerts.len() > 1 {
            format!("  (+{} 条预警，按 2 查看)", snap.alerts.len() - 1)
        } else {
            String::new()
        };
        lines.push(Line::from(vec![
            Span::styled(
                " ⚠ 战术预警: ",
                Style::default().fg(col).add_modifier(Modifier::BOLD),
            ),
            Span::styled(&alert.message, Style::default().fg(col)),
            Span::styled(more, Theme::muted()),
        ]));
    }

    let block = Block::default()
        .borders(Borders::BOTTOM)
        .border_style(Style::default().fg(Theme::BORDER_GOLD))
        .style(Style::default().bg(Theme::BG_PANEL));

    f.render_widget(Paragraph::new(lines).block(block), area);
}

fn draw_map_panel(f: &mut Frame, area: Rect, snap: &ExpeditionSnapshot, app: &mut AppState, g: Glyphs) {
    let title_left = format!(
        " {} 全图透视 · 当前位置: {} ",
        g.crown, snap.in_area
    );
    let title_right = format!(
        " 缩放:{} · 选区:{} ",
        app.zoom.label(),
        app.selected_area.as_deref().unwrap_or("-")
    );

    let block = Block::default()
        .title(Span::styled(title_left, Theme::title()))
        .title_top(Line::from(Span::styled(title_right, Theme::muted())).right_aligned())
        .borders(Borders::ALL)
        .border_type(if app.ascii {
            BorderType::Plain
        } else {
            BorderType::Rounded
        })
        .border_style(Style::default().fg(Theme::BORDER_GOLD))
        .style(Style::default().bg(Theme::BG_PANEL));

    let inner = block.inner(area);
    f.render_widget(block, area);

    if inner.height < 3 || inner.width < 6 {
        return;
    }

    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Min(3), Constraint::Length(2)])
        .split(inner);

    let tf = render_map_canvas(
        f.buffer_mut(),
        chunks[0],
        snap,
        app.selected_area.as_deref(),
        app.route.as_ref(),
        app.zoom,
        app.pan_x,
        app.pan_y,
        app.tick,
        g,
    );
    app.map_transform = Some(tf);

    // Crisp bottom legend strip inside map frame
    let legend_line1 = Line::from(vec![
        Span::styled(format!(" {}", g.player), Style::default().fg(Theme::EMERALD).add_modifier(Modifier::BOLD)),
        Span::styled("当前 ", Theme::muted()),
        Span::styled("A-Z", Style::default().fg(Theme::CYAN).add_modifier(Modifier::BOLD)),
        Span::styled("空房 ", Theme::muted()),
        Span::styled("A-Z", Style::default().fg(Theme::CRIMSON).add_modifier(Modifier::BOLD)),
        Span::styled("战斗房 ", Theme::muted()),
        Span::styled(format!("{}", g.quest), Style::default().fg(Theme::GOLD).add_modifier(Modifier::BOLD)),
        Span::styled("任务 ", Theme::muted()),
        Span::styled(format!("{}/{}", g.secret_room, g.secret_door), Style::default().fg(Theme::AMETHYST).add_modifier(Modifier::BOLD)),
        Span::styled("隐藏 ", Theme::muted()),
        Span::styled(format!("{}", g.battle), Style::default().fg(Theme::CRIMSON).add_modifier(Modifier::BOLD)),
        Span::styled("战斗 ", Theme::muted()),
        Span::styled(format!("{}", g.obstacle), Style::default().fg(Theme::CRIMSON).add_modifier(Modifier::BOLD)),
        Span::styled("障碍 ", Theme::muted()),
        Span::styled(format!("{}", g.trap), Style::default().fg(Theme::AMBER).add_modifier(Modifier::BOLD)),
        Span::styled("陷阱 ", Theme::muted()),
        Span::styled(format!("{}", g.hunger), Style::default().fg(Theme::COBALT).add_modifier(Modifier::BOLD)),
        Span::styled("饥饿 ", Theme::muted()),
        Span::styled(format!("{}", g.curio), Style::default().fg(Theme::PARCHMENT)),
        Span::styled("奇物 ", Theme::muted()),
        Span::styled(format!("{}{}", g.route_h, g.route_h), Style::default().fg(Theme::ROUTE_GOLD).add_modifier(Modifier::BOLD)),
        Span::styled("路径", Theme::muted()),
    ]);

    let route_hint = if let Some(r) = &app.route {
        if r.from_area == r.to_area {
            Line::from(Span::styled(
                " 提示: 用方向键/hjkl 或鼠标点击任意房间/走廊，即时规划最短路线与威胁评估",
                Style::default().fg(Theme::MUTED),
            ))
        } else {
            Line::from(vec![
                Span::styled(" 规划路线: ", Style::default().fg(Theme::GOLD).add_modifier(Modifier::BOLD)),
                Span::styled(r.areas.join(" → "), Style::default().fg(Theme::ROUTE_GOLD)),
            ])
        }
    } else {
        Line::from(Span::styled(
            " 提示: 点击地图任意节点查看详情与路径",
            Theme::muted(),
        ))
    };

    f.render_widget(
        Paragraph::new(vec![legend_line1, route_hint])
            .style(Style::default().bg(Theme::BG_ELEVATED)),
        chunks[1],
    );
}

fn draw_side_panel(f: &mut Frame, area: Rect, snap: &ExpeditionSnapshot, app: &AppState, g: Glyphs) {
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(3), Constraint::Min(6)])
        .split(area);

    let tab_titles: Vec<Line> = RightTab::ALL
        .iter()
        .map(|t| Line::from(Span::raw(format!(" {} ", t.title()))))
        .collect();
    let selected_idx = RightTab::ALL
        .iter()
        .position(|&t| t == app.tab)
        .unwrap_or(0);

    let tabs = Tabs::new(tab_titles)
        .select(selected_idx)
        .style(Style::default().fg(Theme::MUTED).bg(Theme::BG_PANEL))
        .highlight_style(
            Style::default()
                .fg(Theme::BG_VOID)
                .bg(Theme::GOLD)
                .add_modifier(Modifier::BOLD),
        )
        .divider(Span::styled("│", Style::default().fg(Theme::BORDER_MUTED)))
        .block(
            Block::default()
                .borders(Borders::ALL)
                .border_type(if app.ascii {
                    BorderType::Plain
                } else {
                    BorderType::Rounded
                })
                .border_style(Style::default().fg(Theme::BORDER_MUTED))
                .style(Style::default().bg(Theme::BG_PANEL)),
        );
    f.render_widget(tabs, chunks[0]);

    let body_block = Block::default()
        .borders(Borders::ALL)
        .border_type(if app.ascii {
            BorderType::Plain
        } else {
            BorderType::Rounded
        })
        .border_style(Style::default().fg(Theme::BORDER_MUTED))
        .padding(Padding::horizontal(1))
        .style(Style::default().bg(Theme::BG_PANEL));

    let lines = match app.tab {
        RightTab::Inspector => build_inspector_lines(snap, app, g),
        RightTab::Objectives => build_objectives_lines(snap, app, g),
        RightTab::Party => build_party_lines(snap, g),
        RightTab::Curios => build_curios_lines(snap, g),
    };

    let para = Paragraph::new(lines)
        .block(body_block)
        .wrap(Wrap { trim: false })
        .scroll((app.side_scroll, 0));
    f.render_widget(para, chunks[1]);
}

fn build_inspector_lines<'a>(
    snap: &'a ExpeditionSnapshot,
    app: &'a AppState,
    g: Glyphs,
) -> Vec<Line<'a>> {
    let mut lines: Vec<Line<'a>> = Vec::new();

    let Some(area_id) = app.selected_area.as_deref() else {
        lines.push(Line::from(Span::styled("未选中任何区域", Theme::muted())));
        return lines;
    };
    let Some(area) = snap.map.area(area_id) else {
        lines.push(Line::from(Span::styled("区域数据已更新", Theme::muted())));
        return lines;
    };

    let kind_label = if area.is_secret {
        "隐藏房间"
    } else if area.kind == AreaKind::Room {
        "房间"
    } else {
        "走廊"
    };

    let mut header_spans = vec![
        Span::styled(
            format!("{kind_label} {} ", area.id),
            Style::default()
                .fg(Theme::GOLD)
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            format!("[{}]", area.knowledge.label_zh()),
            Style::default().fg(match area.knowledge {
                Knowledge::Visited => Theme::MUTED,
                Knowledge::Scouted => Theme::CYAN,
                Knowledge::Unexplored => Theme::PARCHMENT,
                Knowledge::Hidden => Theme::AMETHYST,
            }),
        ),
    ];

    if area.id == snap.in_area {
        header_spans.push(Span::styled(
            "  @ 当前位置",
            Style::default()
                .fg(Theme::EMERALD)
                .add_modifier(Modifier::BOLD),
        ));
    } else if area.is_entrance {
        header_spans.push(Span::styled(
            "  (副本入口)",
            Style::default().fg(Theme::CYAN),
        ));
    }
    lines.push(Line::from(header_spans));

    if let Some((a, b)) = &area.endpoints {
        lines.push(Line::from(vec![
            Span::styled("连接通道: ", Theme::muted()),
            Span::styled(format!("{a}  ↔  {b}"), Style::default().fg(Theme::CYAN)),
            Span::styled(
                format!("  (tile0 近 {a}，tile{} 近 {b})", area.tiles.len().saturating_sub(1)),
                Theme::muted(),
            ),
        ]));
    }

    lines.push(Line::from(Span::styled(
        "────────────────────────────────────────",
        Style::default().fg(Theme::BORDER_MUTED),
    )));

    // Tactical Route Card
    if let Some(route) = &app.route
        && route.from_area != route.to_area
    {
        lines.push(Line::from(vec![
            Span::styled(
                format!("{} 最短路径评估 ", g.crown),
                Style::default()
                    .fg(Theme::ROUTE_GOLD)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                format!(
                    "({} 房间 · {} 格走廊)",
                    route.rooms_crossed, route.corridor_tiles
                ),
                Theme::muted(),
            ),
        ]));
        lines.push(Line::from(vec![
            Span::styled("  途经: ", Theme::muted()),
            Span::styled(
                format!("{} {}战  ", g.battle, route.battles),
                Style::default().fg(if route.battles > 0 {
                    Theme::CRIMSON
                } else {
                    Theme::MUTED
                }),
            ),
            Span::styled(
                format!("{} {}障  ", g.obstacle, route.obstacles),
                Style::default().fg(if route.obstacles > 0 {
                    Theme::AMBER
                } else {
                    Theme::MUTED
                }),
            ),
            Span::styled(
                format!("{} {}陷  ", g.trap, route.traps),
                Style::default().fg(if route.traps > 0 {
                    Theme::GOLD
                } else {
                    Theme::MUTED
                }),
            ),
            Span::styled(
                format!("{} {}饥  ", g.hunger, route.hunger_checks),
                Style::default().fg(if route.hunger_checks > 0 {
                    Theme::COBALT
                } else {
                    Theme::MUTED
                }),
            ),
            Span::styled(
                format!("{} {}奇物", g.curio, route.curios),
                Style::default().fg(Theme::PARCHMENT),
            ),
        ]));

        // Route supply feasibility check
        let shovels = snap.supply_count("shovel") as usize;
        if route.obstacles > 0 {
            if shovels >= route.obstacles {
                lines.push(Line::from(Span::styled(
                    format!(
                        "  {} 铲子充足 (路径需 {} 把 / 背包现有 {} 把)",
                        g.ok, route.obstacles, shovels
                    ),
                    Style::default().fg(Theme::EMERALD),
                )));
            } else {
                lines.push(Line::from(Span::styled(
                    format!(
                        "  {} 铲子不足！(路径需 {} 把 / 背包仅剩 {} 把)",
                        g.missing, route.obstacles, shovels
                    ),
                    Style::default()
                        .fg(Theme::CRIMSON)
                        .add_modifier(Modifier::BOLD),
                )));
            }
        }
        lines.push(Line::from(""));
    }

    // Tile-by-tile breakdown with backpack supply awareness!
    lines.push(Line::from(Span::styled(
        "区域事件与格点明细:",
        Style::default()
            .fg(Theme::PARCHMENT)
            .add_modifier(Modifier::BOLD),
    )));

    let mut has_any_event = false;
    for tile in &area.tiles {
        let is_empty = tile.content == TileContent::Empty && tile.curio.is_none();
        if is_empty && area.kind == AreaKind::Corridor {
            lines.push(Line::from(vec![
                Span::styled(format!("  {:<6} ", tile.key), Style::default().fg(Theme::DIM)),
                Span::styled("空走廊格", Style::default().fg(Theme::DIM)),
            ]));
            continue;
        }
        has_any_event = true;

        let (tag_col, icon) = match tile.content {
            TileContent::Battle | TileContent::BattleAndCurio | TileContent::BattleAndTreasure => {
                (Theme::CRIMSON, g.battle)
            }
            TileContent::BossBattle => (Theme::CRIMSON, g.boss),
            TileContent::QuestRoom | TileContent::BattleAndQuestCurio => (Theme::GOLD, g.quest),
            TileContent::SecretEntrance | TileContent::SecretTreasure => {
                (Theme::AMETHYST, g.secret_door)
            }
            TileContent::Obstacle => (Theme::CRIMSON, g.obstacle),
            TileContent::Trap => (Theme::AMBER, g.trap),
            TileContent::HungerCheck => (Theme::COBALT, g.hunger),
            TileContent::Curio => (Theme::PARCHMENT, g.curio),
            _ => (Theme::CYAN, g.empty_dot),
        };

        let mut row = vec![
            Span::styled(format!("  {:<6} ", tile.key), Theme::muted()),
            Span::styled(
                format!("{icon} {}", tile.content.label_zh()),
                Style::default().fg(tag_col).add_modifier(Modifier::BOLD),
            ),
        ];

        if tile.content == TileContent::SecretEntrance
            && let Some(target) = &tile.door_to
        {
            row.push(Span::styled(
                format!(" → 通往 {target}"),
                Style::default()
                    .fg(Theme::AMETHYST)
                    .add_modifier(Modifier::BOLD),
            ));
        }
        lines.push(Line::from(row));

        if tile.content == TileContent::Obstacle {
            let cnt = snap.supply_count("shovel");
            lines.push(supply_check_line("shovel", cnt, g));
        }

        if let Some(curio) = &tile.curio {
            let risk_col = Theme::risk_color(curio.risk);
            lines.push(Line::from(vec![
                Span::raw("         "),
                Span::styled(
                    format!("{} {}", g.curio, curio.name),
                    Style::default().fg(risk_col).add_modifier(Modifier::BOLD),
                ),
            ]));
            if !curio.tip.is_empty() {
                lines.push(Line::from(vec![
                    Span::raw("         "),
                    Span::styled(format!("建议: {}", curio.tip), Style::default().fg(Theme::PARCHMENT)),
                ]));
            }
            if let Some(req) = &curio.recommended_supply {
                let cnt = snap.supply_count(req);
                lines.push(supply_check_line(req, cnt, g));
            }
            if let Some(alt) = &curio.alt_supply {
                let cnt = snap.supply_count(alt);
                let status_col = if cnt > 0 { Theme::CYAN } else { Theme::MUTED };
                let mark = if cnt > 0 { g.ok } else { g.missing };
                lines.push(Line::from(Span::styled(
                    format!(
                        "         备选: {mark} {} {} ×{cnt}",
                        supply_icon(alt),
                        supply_name(alt)
                    ),
                    Style::default().fg(status_col),
                )));
            }
        }
    }

    if !has_any_event {
        lines.push(Line::from(Span::styled(
            "  (整条走廊畅通无阻，无任何事件)",
            Style::default().fg(Theme::EMERALD),
        )));
    }

    lines
}

fn supply_check_line(supply_id: &str, count: i32, g: Glyphs) -> Line<'static> {
    let icon = supply_icon(supply_id);
    let name = supply_name(supply_id);
    if count > 0 {
        Line::from(vec![
            Span::raw("         "),
            Span::styled(
                format!("{} 背包可用: {icon} {name} ×{count}", g.ok),
                Style::default()
                    .fg(Theme::EMERALD)
                    .add_modifier(Modifier::BOLD),
            ),
        ])
    } else {
        Line::from(vec![
            Span::raw("         "),
            Span::styled(
                format!("{} 背包缺失: {icon} {name} (×0)", g.missing),
                Style::default()
                    .fg(Theme::CRIMSON)
                    .add_modifier(Modifier::BOLD),
            ),
        ])
    }
}

fn build_objectives_lines<'a>(
    snap: &'a ExpeditionSnapshot,
    app: &'a AppState,
    g: Glyphs,
) -> Vec<Line<'a>> {
    let mut lines: Vec<Line<'a>> = Vec::new();

    if !snap.alerts.is_empty() {
        lines.push(Line::from(Span::styled(
            "【战术预警】",
            Style::default()
                .fg(Theme::CRIMSON)
                .add_modifier(Modifier::BOLD),
        )));
        for a in &snap.alerts {
            lines.push(Line::from(vec![
                Span::styled("  ⚠ ", Style::default().fg(Theme::alert_color(a.severity))),
                Span::styled(a.message.clone(), Style::default().fg(Theme::alert_color(a.severity))),
            ]));
        }
        lines.push(Line::from(""));
    }

    lines.push(Line::from(Span::styled(
        "【全图关键目标】 (按 [ / ] 顺序跳转并规划路线)",
        Theme::title(),
    )));

    let all = app.all_objectives();
    if all.is_empty() {
        lines.push(Line::from(Span::styled(
            "  当前地图未检测到特殊目标点。",
            Theme::muted(),
        )));
        return lines;
    }

    for (idx, obj) in all.iter().enumerate() {
        let is_sel = idx == app.objective_cursor;
        let (icon, col) = match obj.category {
            ObjectiveCategory::Quest => (g.quest, Theme::GOLD),
            ObjectiveCategory::Boss => (g.boss, Theme::CRIMSON),
            ObjectiveCategory::Secret => (g.secret_door, Theme::AMETHYST),
            ObjectiveCategory::DangerCurio => (g.danger_curio, Theme::CRIMSON),
            ObjectiveCategory::Obstacle => (g.obstacle, Theme::AMBER),
            ObjectiveCategory::Hunger => (g.hunger, Theme::COBALT),
            ObjectiveCategory::Trap => (g.trap, Theme::GOLD),
        };
        let prefix = if is_sel { "▶ " } else { "  " };
        let bg = if is_sel { Theme::BG_SELECT } else { Theme::BG_PANEL };
        lines.push(Line::from(vec![
            Span::styled(prefix, Style::default().fg(Theme::GOLD).bg(bg)),
            Span::styled(
                format!("{icon} "),
                Style::default().fg(col).bg(bg).add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                obj.summary.clone(),
                Style::default()
                    .fg(if is_sel { Theme::PARCHMENT } else { col })
                    .bg(bg)
                    .add_modifier(if is_sel { Modifier::BOLD } else { Modifier::empty() }),
            ),
        ]));
    }

    lines
}

fn build_party_lines<'a>(snap: &'a ExpeditionSnapshot, g: Glyphs) -> Vec<Line<'a>> {
    let mut lines: Vec<Line<'a>> = Vec::new();
    lines.push(Line::from(Span::styled("【出战队伍】", Theme::title())));

    if snap.party.is_empty() {
        lines.push(Line::from(Span::styled(
            "  未读取到英雄名册信息 (persist.roster.json)",
            Theme::muted(),
        )));
    } else {
        for hero in &snap.party {
            let stress = hero.stress.unwrap_or(0.0);
            let stress_col = if stress >= 100.0 {
                Theme::CRIMSON
            } else if stress >= 60.0 {
                Theme::AMBER
            } else {
                Theme::PARCHMENT
            };
            let stress_blocks = ((stress.clamp(0.0, 200.0) / 200.0) * 10.0).round() as usize;
            let bar = format!(
                "{}{}",
                "█".repeat(stress_blocks),
                "░".repeat(10usize.saturating_sub(stress_blocks))
            );
            let hp_str = hero
                .hp
                .map(|v| format!("{v:.0}"))
                .unwrap_or_else(|| "?".into());
            lines.push(Line::from(vec![
                Span::styled(
                    format!("  {} ", hero.name),
                    Style::default()
                        .fg(Theme::PARCHMENT)
                        .add_modifier(Modifier::BOLD),
                ),
                Span::styled(format!("({})", hero.class_zh), Style::default().fg(Theme::CYAN)),
            ]));
            lines.push(Line::from(vec![
                Span::styled("    HP: ", Theme::muted()),
                Span::styled(
                    format!("{hp_str:<4} "),
                    Style::default()
                        .fg(Theme::EMERALD)
                        .add_modifier(Modifier::BOLD),
                ),
                Span::styled("压力: ", Theme::muted()),
                Span::styled(
                    format!("{stress:>3.0}/200 "),
                    Style::default().fg(stress_col).add_modifier(Modifier::BOLD),
                ),
                Span::styled(bar, Style::default().fg(stress_col)),
            ]));
        }
    }

    lines.push(Line::from(""));
    lines.push(Line::from(Span::styled("【背包补给】", Theme::title())));
    if snap.supplies.is_empty() {
        lines.push(Line::from(Span::styled("  背包无消耗补给", Theme::muted())));
    } else {
        for s in snap.supplies.values() {
            let icon = supply_icon(&s.id);
            let col = if s.amount <= 1 && matches!(s.id.as_str(), "shovel" | "torch" | "food") {
                Theme::AMBER
            } else {
                Theme::PARCHMENT
            };
            lines.push(Line::from(vec![
                Span::styled(format!("  {icon} {:<10} ", s.name_zh), Style::default().fg(col)),
                Span::styled(
                    format!("×{}", s.amount),
                    Style::default()
                        .fg(Theme::EMERALD)
                        .add_modifier(Modifier::BOLD),
                ),
            ]));
        }
    }

    if !snap.extra_loot.is_empty() {
        lines.push(Line::from(""));
        lines.push(Line::from(Span::styled(
            format!("【战利品与任务物品】 ({})", g.crown),
            Theme::title(),
        )));
        let mut grouped: BTreeMap<String, i32> = BTreeMap::new();
        for l in &snap.extra_loot {
            let label = if l.id.is_empty() {
                l.item_type.clone()
            } else {
                format!("{} ({})", l.id, l.item_type)
            };
            *grouped.entry(label).or_insert(0) += l.amount;
        }
        for (k, v) in grouped {
            lines.push(Line::from(vec![
                Span::styled(format!("  · {k}: "), Theme::muted()),
                Span::styled(format!("×{v}"), Style::default().fg(Theme::GOLD)),
            ]));
        }
    }

    lines
}

fn build_curios_lines<'a>(snap: &'a ExpeditionSnapshot, g: Glyphs) -> Vec<Line<'a>> {
    let mut lines: Vec<Line<'a>> = Vec::new();
    lines.push(Line::from(Span::styled(
        format!("【本图全部奇物】 (共 {} 处)", snap.stats.curios_total),
        Theme::title(),
    )));

    struct CurioGroup<'b> {
        name: &'b str,
        tip: &'b str,
        req: Option<&'b str>,
        risk: crate::game::catalog::CurioRisk,
        locs: Vec<String>,
    }

    let mut groups: BTreeMap<String, CurioGroup<'a>> = BTreeMap::new();
    for area in snap.map.areas.values() {
        for tile in &area.tiles {
            if let Some(c) = &tile.curio {
                let loc = if area.kind == AreaKind::Room {
                    area.id.clone()
                } else {
                    format!("{}.{}", area.id, tile.key)
                };
                groups
                    .entry(c.name.clone())
                    .and_modify(|grp| grp.locs.push(loc.clone()))
                    .or_insert(CurioGroup {
                        name: &c.name,
                        tip: &c.tip,
                        req: c.recommended_supply.as_deref(),
                        risk: c.risk,
                        locs: vec![loc],
                    });
            }
        }
    }

    if groups.is_empty() {
        lines.push(Line::from(Span::styled("  本图没有检测到奇物。", Theme::muted())));
        return lines;
    }

    for grp in groups.values() {
        let col = Theme::risk_color(grp.risk);
        let mut head = vec![
            Span::styled(
                format!("  {} {} ", g.curio, grp.name),
                Style::default().fg(col).add_modifier(Modifier::BOLD),
            ),
            Span::styled(format!("×{}  ", grp.locs.len()), Style::default().fg(Theme::GOLD)),
        ];
        if let Some(req) = grp.req {
            let have = snap.supply_count(req);
            if have > 0 {
                head.push(Span::styled(
                    format!("[{} {}×{have}]", g.ok, supply_name(req)),
                    Style::default().fg(Theme::EMERALD),
                ));
            } else {
                head.push(Span::styled(
                    format!("[{} 缺{}]", g.missing, supply_name(req)),
                    Style::default().fg(Theme::CRIMSON),
                ));
            }
        }
        lines.push(Line::from(head));
        lines.push(Line::from(Span::styled(
            format!("     位置: {}", grp.locs.join(", ")),
            Theme::muted(),
        )));
        if !grp.tip.is_empty() {
            lines.push(Line::from(Span::styled(
                format!("     用法: {}", grp.tip),
                Style::default().fg(Theme::PARCHMENT),
            )));
        }
    }

    lines
}

fn draw_footer(f: &mut Frame, area: Rect, snap: &ExpeditionSnapshot, app: &AppState, _g: Glyphs) {
    let keys = Line::from(vec![
        key_chip(" ↑↓←→/hjkl "),
        Span::styled("选区 ", Theme::muted()),
        key_chip(" g "),
        Span::styled("任务 ", Theme::muted()),
        key_chip(" s "),
        Span::styled("隐藏房 ", Theme::muted()),
        key_chip(" c "),
        Span::styled("居中 ", Theme::muted()),
        key_chip(" 1-4 "),
        Span::styled("切换面板 ", Theme::muted()),
        key_chip(" +/-/0 "),
        Span::styled("缩放 ", Theme::muted()),
        key_chip(" P "),
        Span::styled("切档 ", Theme::muted()),
        key_chip(" ? "),
        Span::styled("帮助 ", Theme::muted()),
        key_chip(" q "),
        Span::styled("退出", Theme::muted()),
    ]);

    let second_line = if let Some(toast) = app.active_toast() {
        Line::from(Span::styled(
            format!(" ✦ {toast}"),
            Style::default()
                .fg(Theme::EMERALD)
                .add_modifier(Modifier::BOLD),
        ))
    } else {
        Line::from(Span::styled(
            format!(" {}", ancestor_quote(snap.torchlight)),
            Style::default()
                .fg(Theme::MUTED)
                .add_modifier(Modifier::ITALIC),
        ))
    };

    f.render_widget(
        Paragraph::new(vec![keys, second_line]).style(Style::default().bg(Theme::BG_VOID)),
        area,
    );
}

fn key_chip(text: &'static str) -> Span<'static> {
    Span::styled(
        text,
        Style::default()
            .fg(Theme::GOLD)
            .bg(Theme::BG_ELEVATED)
            .add_modifier(Modifier::BOLD),
    )
}

fn draw_hamlet_standby(f: &mut Frame, dir: String, tick: u64, g: Glyphs, area: Rect) {
    let pulse = if (tick / 3).is_multiple_of(2) { "●" } else { "○" };
    let crown_art = [
        "          ▲   ▲   ▲   ▲   ▲          ",
        "         ╲│╲ ╲│╱ ╲│╱ ╱│╱ ╱│╱         ",
        "      ════╩═══╩═══╩═══╩═══╩════      ",
        "        DARKEST DUNGEON PEEKER       ",
    ];

    let mut lines: Vec<Line> = vec![Line::from(""), Line::from("")];
    for row in crown_art {
        lines.push(Line::from(Span::styled(
            row,
            Style::default()
                .fg(Theme::GOLD)
                .add_modifier(Modifier::BOLD),
        )));
    }
    lines.push(Line::from(""));
    lines.push(Line::from(Span::styled(
        format!("{pulse} 队伍当前位于城镇 (Hamlet) · 正在静默监听存档变更..."),
        Style::default()
            .fg(Theme::CYAN)
            .add_modifier(Modifier::BOLD),
    )));
    lines.push(Line::from(Span::styled(
        format!("监听目录: {dir}"),
        Theme::muted(),
    )));
    lines.push(Line::from(""));
    lines.push(Line::from(Span::styled(
        HAMLET_QUOTES[0],
        Style::default()
            .fg(Theme::PARCHMENT)
            .add_modifier(Modifier::ITALIC),
    )));
    lines.push(Line::from(Span::styled(HAMLET_QUOTES[1], Theme::muted())));
    lines.push(Line::from(""));
    lines.push(Line::from(vec![
        key_chip(" D "),
        Span::styled(" 体验内置演示远征   ", Theme::text()),
        key_chip(" P "),
        Span::styled(" 切换存档槽位   ", Theme::text()),
        key_chip(" q "),
        Span::styled(" 退出", Theme::text()),
    ]));

    let card = centered_rect(76, 18, area);
    let block = Block::default()
        .title(Span::styled(
            format!(" {} 城镇休整 · HAMLET STANDBY ", g.crown),
            Theme::title(),
        ))
        .borders(Borders::ALL)
        .border_type(BorderType::Double)
        .border_style(Style::default().fg(Theme::BORDER_GOLD))
        .style(Style::default().bg(Theme::BG_PANEL));

    f.render_widget(
        Paragraph::new(lines)
            .alignment(Alignment::Center)
            .block(block)
            .wrap(Wrap { trim: false }),
        card,
    );
}

fn draw_loading_screen(f: &mut Frame, dir: String, tick: u64, g: Glyphs, area: Rect) {
    let spinner = ["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"];
    let frame = spinner[(tick as usize) % spinner.len()];
    let card = centered_rect(64, 9, area);
    let block = Block::default()
        .title(Span::styled(
            format!(" {} 正在解码二进制 DSON 存档 ", g.crown),
            Theme::title(),
        ))
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(Theme::BORDER_GOLD))
        .style(Style::default().bg(Theme::BG_PANEL));

    let lines = vec![
        Line::from(""),
        Line::from(Span::styled(
            format!("{frame} 正在以纯只读模式解析存档..."),
            Style::default().fg(Theme::GOLD).add_modifier(Modifier::BOLD),
        )),
        Line::from(""),
        Line::from(Span::styled(dir, Theme::muted())),
    ];
    f.render_widget(
        Paragraph::new(lines)
            .alignment(Alignment::Center)
            .block(block),
        card,
    );
}

fn draw_error_screen(f: &mut Frame, msg: &str, g: Glyphs, area: Rect) {
    let card = centered_rect(76, 12, area);
    let block = Block::default()
        .title(Span::styled(
            format!(" {} 读取存档受阻 ", g.crown),
            Style::default()
                .fg(Theme::CRIMSON)
                .add_modifier(Modifier::BOLD),
        ))
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(Theme::CRIMSON))
        .style(Style::default().bg(Theme::BG_PANEL));

    let lines = vec![
        Line::from(""),
        Line::from(Span::styled(msg.to_string(), Style::default().fg(Theme::PARCHMENT))),
        Line::from(""),
        Line::from(vec![
            key_chip(" D "),
            Span::styled(" 进入演示模式   ", Theme::text()),
            key_chip(" P "),
            Span::styled(" 选择存档目录   ", Theme::text()),
            key_chip(" q "),
            Span::styled(" 退出", Theme::text()),
        ]),
    ];
    f.render_widget(
        Paragraph::new(lines)
            .alignment(Alignment::Center)
            .block(block)
            .wrap(Wrap { trim: false }),
        card,
    );
}

fn draw_help_modal(f: &mut Frame, area: Rect, g: Glyphs) {
    let modal = centered_rect(72, 22, area);
    f.render_widget(Clear, modal);

    let lines = vec![
        Line::from(Span::styled("【导航与交互】", Theme::title())),
        Line::from("  ↑↓←→ / h j k l    在地图上按空间方向切换选中房间或走廊"),
        Line::from("  鼠标左键点击      直接点击地图上的任意房间或走廊查看详情与路线"),
        Line::from("  鼠标滚轮 / + - 0  缩放地图 (1× 紧凑 / 2× 标准 / 4× 战术 / 0 自动)"),
        Line::from("  Shift + 方向键    自由平移地图视野"),
        Line::from("  Tab / n / p       在全图重要节点之间循环跳转"),
        Line::from("  g / s / c         一键跳转: 任务目标 / 隐藏房间 / 居中当前位置 @"),
        Line::from("  [ / ]             按顺序遍历全图目标列表"),
        Line::from(""),
        Line::from(Span::styled("【面板与存档】", Theme::title())),
        Line::from("  1 / 2 / 3 / 4     切换右侧面板 (详情 / 目标预警 / 队伍背包 / 奇物总览)"),
        Line::from("  PgUp / PgDn / u d 滚动右侧面板内容"),
        Line::from("  P                 打开存档切换器（支持切换本地 Steam 槽位或演示模式）"),
        Line::from("  D                 一键进入内置演示远征"),
        Line::from("  ? / Esc / q       关闭弹窗 / 退出程序"),
        Line::from(""),
        Line::from(Span::styled(
            "  承诺: 本工具严格只读，绝不打开写句柄，绝不修改任何存档文件。",
            Style::default().fg(Theme::EMERALD),
        )),
    ];

    let block = Block::default()
        .title(Span::styled(
            format!(" {} 快捷键与使用指南 (按 Esc / ? 关闭) ", g.crown),
            Theme::title(),
        ))
        .borders(Borders::ALL)
        .border_type(BorderType::Double)
        .border_style(Style::default().fg(Theme::BORDER_GOLD))
        .padding(Padding::uniform(1))
        .style(Style::default().bg(Theme::BG_ELEVATED).fg(Theme::PARCHMENT));

    f.render_widget(Paragraph::new(lines).block(block), modal);
}

fn draw_profile_picker_modal(
    f: &mut Frame,
    area: Rect,
    profiles: &[crate::game::model::ProfileCandidate],
    selected: usize,
    g: Glyphs,
) {
    let modal = centered_rect(72, 16, area);
    f.render_widget(Clear, modal);

    let mut lines = vec![
        Line::from(Span::styled(
            "使用 ↑/↓ 选择存档槽位，按 Enter 切换，Esc 取消:",
            Theme::muted(),
        )),
        Line::from(""),
    ];

    for (idx, p) in profiles.iter().enumerate() {
        let is_sel = idx == selected;
        let bg = if is_sel { Theme::BG_SELECT } else { Theme::BG_ELEVATED };
        let status = if p.in_expedition {
            Span::styled(
                "[远征中]",
                Style::default()
                    .fg(Theme::EMERALD)
                    .bg(bg)
                    .add_modifier(Modifier::BOLD),
            )
        } else {
            Span::styled("[城镇中]", Style::default().fg(Theme::MUTED).bg(bg))
        };
        lines.push(Line::from(vec![
            Span::styled(
                if is_sel { " ▶ " } else { "   " },
                Style::default().fg(Theme::GOLD).bg(bg),
            ),
            status,
            Span::styled(
                format!(" {} ", p.label),
                Style::default()
                    .fg(Theme::PARCHMENT)
                    .bg(bg)
                    .add_modifier(if is_sel { Modifier::BOLD } else { Modifier::empty() }),
            ),
            Span::styled(
                format!("({})", p.dir.display()),
                Style::default().fg(Theme::MUTED).bg(bg),
            ),
        ]));
    }

    // Last option: Built-in Demo Expedition
    let demo_idx = profiles.len();
    let is_demo_sel = selected == demo_idx;
    let bg = if is_demo_sel {
        Theme::BG_SELECT
    } else {
        Theme::BG_ELEVATED
    };
    lines.push(Line::from(vec![
        Span::styled(
            if is_demo_sel { " ▶ " } else { "   " },
            Style::default().fg(Theme::GOLD).bg(bg),
        ),
        Span::styled(
            "[内置演示]",
            Style::default()
                .fg(Theme::AMETHYST)
                .bg(bg)
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            " 遗迹 Lv.3 中型收集远征 (含隐藏房与全部战术要素)",
            Style::default().fg(Theme::PARCHMENT).bg(bg),
        ),
    ]));

    let block = Block::default()
        .title(Span::styled(
            format!(" {} 存档槽位切换 ", g.crown),
            Theme::title(),
        ))
        .borders(Borders::ALL)
        .border_type(BorderType::Double)
        .border_style(Style::default().fg(Theme::BORDER_GOLD))
        .padding(Padding::uniform(1))
        .style(Style::default().bg(Theme::BG_ELEVATED));

    f.render_widget(Paragraph::new(lines).block(block), modal);
}

fn centered_rect(max_w: u16, max_h: u16, r: Rect) -> Rect {
    let w = max_w.min(r.width.saturating_sub(2)).max(20);
    let h = max_h.min(r.height.saturating_sub(2)).max(8);
    let x = r.x + (r.width.saturating_sub(w)) / 2;
    let y = r.y + (r.height.saturating_sub(h)) / 2;
    Rect::new(x, y, w, h)
}
