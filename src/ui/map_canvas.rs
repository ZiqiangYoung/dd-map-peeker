use std::collections::BTreeSet;

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};

use crate::game::catalog::CurioRisk;
use crate::game::model::{Area, ExpeditionSnapshot, Knowledge, Tile, TileContent};
use crate::game::pathfinder::RoutePlan;
use crate::ui::theme::{Glyphs, Theme};

/// Map zoom modes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ZoomLevel {
    Auto,
    Compact,  // 1x1 cell per grid unit
    Balanced, // 2x1 cells per grid unit (aspect-square!)
    Tactical, // 4x2 cells per grid unit (detailed room badges + rails)
}

impl ZoomLevel {
    pub fn label(self) -> &'static str {
        match self {
            Self::Auto => "自动",
            Self::Compact => "紧凑 1×",
            Self::Balanced => "标准 2×",
            Self::Tactical => "战术 4×",
        }
    }

    pub fn zoom_in(self, effective: EffectiveZoom) -> Self {
        match effective {
            EffectiveZoom::Compact => Self::Balanced,
            EffectiveZoom::Balanced | EffectiveZoom::Tactical => Self::Tactical,
        }
    }

    pub fn zoom_out(self, effective: EffectiveZoom) -> Self {
        match effective {
            EffectiveZoom::Tactical => Self::Balanced,
            EffectiveZoom::Balanced | EffectiveZoom::Compact => Self::Compact,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EffectiveZoom {
    Compact,
    Balanced,
    Tactical,
}

impl EffectiveZoom {
    pub fn cell_size(self) -> (i32, i32) {
        match self {
            Self::Compact => (1, 1),
            Self::Balanced => (2, 1),
            Self::Tactical => (4, 2),
        }
    }
}

/// Cached screen-to-map transform for mouse hit-testing.
#[derive(Debug, Clone, Copy)]
pub struct MapTransform {
    pub inner: Rect,
    pub origin_x: i32,
    pub origin_y: i32,
    pub cell_w: i32,
    pub cell_h: i32,
    pub effective_zoom: EffectiveZoom,
}

impl MapTransform {
    /// Convert terminal screen coordinates `(col, row)` back to normalized map `(gx, gy)`.
    pub fn screen_to_grid(&self, col: u16, row: u16) -> Option<(i32, i32)> {
        if col < self.inner.x
            || row < self.inner.y
            || col >= self.inner.x + self.inner.width
            || row >= self.inner.y + self.inner.height
        {
            return None;
        }
        let dx = col as i32 - self.origin_x;
        let dy = row as i32 - self.origin_y;
        let gx = dx.div_euclid(self.cell_w);
        let gy = dy.div_euclid(self.cell_h);
        Some((gx, gy))
    }
}

pub fn resolve_effective_zoom(zoom: ZoomLevel, snap: &ExpeditionSnapshot, inner: Rect) -> EffectiveZoom {
    match zoom {
        ZoomLevel::Compact => EffectiveZoom::Compact,
        ZoomLevel::Balanced => EffectiveZoom::Balanced,
        ZoomLevel::Tactical => EffectiveZoom::Tactical,
        ZoomLevel::Auto => {
            let w = snap.map.width.max(1);
            let h = snap.map.height.max(1);
            if w * 4 + 2 <= inner.width as i32 && h * 2 < inner.height as i32 {
                EffectiveZoom::Tactical
            } else if w * 2 + 2 <= inner.width as i32 && h < inner.height as i32 {
                EffectiveZoom::Balanced
            } else {
                EffectiveZoom::Compact
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub fn render_map_canvas(
    buf: &mut Buffer,
    inner: Rect,
    snap: &ExpeditionSnapshot,
    selected_area: Option<&str>,
    route: Option<&RoutePlan>,
    zoom: ZoomLevel,
    pan_x: i32,
    pan_y: i32,
    tick: u64,
    glyphs: Glyphs,
) -> MapTransform {
    let effective = resolve_effective_zoom(zoom, snap, inner);
    let (cell_w, cell_h) = effective.cell_size();

    let map_px_w = snap.map.width.max(1) * cell_w;
    let map_px_h = snap.map.height.max(1) * cell_h;

    let origin_x = inner.x as i32 + (inner.width as i32 - map_px_w) / 2 + pan_x;
    let origin_y = inner.y as i32 + (inner.height as i32 - map_px_h) / 2 + pan_y;

    let route_coords: BTreeSet<(i32, i32)> = route
        .map(|r| r.highlighted_coords.clone())
        .unwrap_or_default();

    let pulse_on = (tick / 2).is_multiple_of(2);

    // Subtle stone-dot canvas backdrop
    for y in inner.y..inner.y + inner.height {
        for x in inner.x..inner.x + inner.width {
            if let Some(cell) = buf.cell_mut((x, y)) {
                cell.set_bg(Theme::BG_PANEL);
            }
        }
    }

    // Pass 1: Corridors first so rooms cleanly sit on top of endpoints
    for area in snap.map.corridors() {
        let is_selected = selected_area == Some(area.id.as_str());
        let horizontal = is_horizontal_corridor(area);
        for tile in &area.tiles {
            let sx = origin_x + tile.gx * cell_w;
            let sy = origin_y + tile.gy * cell_h;
            let is_player = snap.in_area == area.id && snap.in_tile_index == Some(tile.index);
            let on_route = route_coords.contains(&(tile.gx, tile.gy));
            draw_corridor_tile(
                buf,
                inner,
                sx,
                sy,
                cell_w,
                cell_h,
                tile,
                horizontal,
                is_player,
                is_selected,
                on_route,
                pulse_on,
                glyphs,
            );
        }
    }

    // Pass 2: Rooms
    for area in snap.map.rooms() {
        let is_selected = selected_area == Some(area.id.as_str());
        let is_player = snap.in_area == area.id;
        let Some(tile) = area.tiles.first() else {
            continue;
        };
        let sx = origin_x + tile.gx * cell_w;
        let sy = origin_y + tile.gy * cell_h;
        let on_route = route_coords.contains(&(tile.gx, tile.gy));

        draw_room_tile(
            buf,
            inner,
            sx,
            sy,
            cell_w,
            cell_h,
            area,
            tile,
            is_player,
            is_selected,
            on_route,
            pulse_on,
            glyphs,
        );
    }

    MapTransform {
        inner,
        origin_x,
        origin_y,
        cell_w,
        cell_h,
        effective_zoom: effective,
    }
}

fn is_horizontal_corridor(area: &Area) -> bool {
    if area.tiles.len() < 2 {
        return true;
    }
    let first = &area.tiles[0];
    let last = area.tiles.last().unwrap();
    (last.gx - first.gx).abs() >= (last.gy - first.gy).abs()
}

fn put_char(buf: &mut Buffer, bounds: Rect, x: i32, y: i32, ch: char, style: Style) {
    if x < bounds.x as i32
        || y < bounds.y as i32
        || x >= (bounds.x + bounds.width) as i32
        || y >= (bounds.y + bounds.height) as i32
    {
        return;
    }
    if let Some(cell) = buf.cell_mut((x as u16, y as u16)) {
        cell.set_char(ch);
        cell.set_style(style);
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_corridor_tile(
    buf: &mut Buffer,
    bounds: Rect,
    sx: i32,
    sy: i32,
    cell_w: i32,
    cell_h: i32,
    tile: &Tile,
    horizontal: bool,
    is_player: bool,
    is_selected: bool,
    on_route: bool,
    pulse_on: bool,
    g: Glyphs,
) {
    let (ch, fg, bold) = corridor_tile_symbol(tile, horizontal, is_player, on_route, pulse_on, g);
    let bg = if is_player {
        Theme::EMERALD_BG
    } else if is_selected {
        Theme::BG_SELECT
    } else if on_route {
        Color::Rgb(42, 34, 18)
    } else {
        Theme::BG_PANEL
    };

    let mut style = Style::default().fg(fg).bg(bg);
    if bold || is_selected || is_player {
        style = style.add_modifier(Modifier::BOLD);
    }

    let rail_ch = if on_route {
        if horizontal { g.route_h } else { g.route_v }
    } else if horizontal {
        g.empty_h
    } else {
        g.empty_v
    };
    let rail_fg = if is_selected {
        Theme::GOLD
    } else if on_route {
        Theme::ROUTE_GOLD
    } else {
        Theme::DIM
    };
    let rail_style = Style::default().fg(rail_fg).bg(bg);

    match (cell_w, cell_h) {
        (1, 1) => {
            put_char(buf, bounds, sx, sy, ch, style);
        }
        (2, 1) => {
            if horizontal {
                put_char(buf, bounds, sx, sy, ch, style);
                put_char(buf, bounds, sx + 1, sy, rail_ch, rail_style);
            } else {
                put_char(buf, bounds, sx, sy, ch, style);
                put_char(buf, bounds, sx + 1, sy, ' ', Style::default().bg(bg));
            }
        }
        _ => {
            // 4x2 tactical layout: center icon on row 0, subtle rail continuation
            if horizontal {
                put_char(buf, bounds, sx, sy, rail_ch, rail_style);
                put_char(buf, bounds, sx + 1, sy, ch, style);
                put_char(buf, bounds, sx + 2, sy, rail_ch, rail_style);
                put_char(buf, bounds, sx + 3, sy, rail_ch, rail_style);
                if is_selected {
                    for dx in 0..4 {
                        put_char(
                            buf,
                            bounds,
                            sx + dx,
                            sy + 1,
                            if dx == 1 { '^' } else { ' ' },
                            Style::default().fg(Theme::GOLD).bg(Theme::BG_PANEL),
                        );
                    }
                }
            } else {
                put_char(buf, bounds, sx + 1, sy, ch, style);
                put_char(buf, bounds, sx + 1, sy + 1, rail_ch, rail_style);
                if is_selected {
                    put_char(
                        buf,
                        bounds,
                        sx,
                        sy,
                        '[',
                        Style::default().fg(Theme::GOLD).bg(Theme::BG_PANEL),
                    );
                    put_char(
                        buf,
                        bounds,
                        sx + 2,
                        sy,
                        ']',
                        Style::default().fg(Theme::GOLD).bg(Theme::BG_PANEL),
                    );
                }
            }
        }
    }
}

fn corridor_tile_symbol(
    tile: &Tile,
    horizontal: bool,
    is_player: bool,
    on_route: bool,
    pulse_on: bool,
    g: Glyphs,
) -> (char, Color, bool) {
    if is_player {
        return (
            g.player,
            if pulse_on {
                Theme::EMERALD_BRIGHT
            } else {
                Theme::EMERALD
            },
            true,
        );
    }

    match tile.content {
        TileContent::SecretEntrance => (g.secret_door, Theme::AMETHYST, true),
        TileContent::Battle => (g.battle, Theme::CRIMSON, true),
        TileContent::BossBattle => (g.boss, Theme::CRIMSON, true),
        TileContent::Trap => (g.trap, Theme::AMBER, true),
        TileContent::Obstacle => (g.obstacle, Theme::CRIMSON, true),
        TileContent::HungerCheck => (g.hunger, Theme::COBALT, true),
        TileContent::Curio => {
            if let Some(cur) = &tile.curio {
                if cur.is_quest {
                    (g.quest, Theme::GOLD, true)
                } else if cur.risk == CurioRisk::Danger {
                    (g.danger_curio, Theme::CRIMSON, true)
                } else {
                    (g.curio, Theme::PARCHMENT, false)
                }
            } else {
                (g.curio, Theme::MUTED, false)
            }
        }
        _ => {
            if on_route {
                (if horizontal { g.route_h } else { g.route_v }, Theme::ROUTE_GOLD, true)
            } else {
                (if horizontal { g.empty_h } else { g.empty_v }, Theme::DIM, false)
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_room_tile(
    buf: &mut Buffer,
    bounds: Rect,
    sx: i32,
    sy: i32,
    cell_w: i32,
    cell_h: i32,
    area: &Area,
    tile: &Tile,
    is_player: bool,
    is_selected: bool,
    on_route: bool,
    pulse_on: bool,
    g: Glyphs,
) {
    let badge = if is_player {
        g.player
    } else if area.is_secret {
        g.secret_room
    } else {
        area.room_badge()
    };

    let (fg, bg) = room_colors(area, tile, is_player, pulse_on);

    let sub_icon = if area.is_secret {
        g.secret_door
    } else if area.has_quest_target() {
        g.quest
    } else if area.has_boss() {
        g.boss
    } else if area.has_battle() {
        g.battle
    } else if tile.curio.is_some() {
        g.curio
    } else if area.is_entrance {
        'E'
    } else {
        ' '
    };

    let base_style = Style::default()
        .fg(fg)
        .bg(bg)
        .add_modifier(Modifier::BOLD);

    let sel_border = Style::default()
        .fg(if is_selected {
            Theme::GOLD
        } else if on_route {
            Theme::ROUTE_GOLD
        } else {
            fg
        })
        .bg(bg)
        .add_modifier(Modifier::BOLD);

    match (cell_w, cell_h) {
        (1, 1) => {
            let st = if is_selected {
                Style::default()
                    .fg(Theme::BG_VOID)
                    .bg(Theme::GOLD)
                    .add_modifier(Modifier::BOLD)
            } else {
                base_style
            };
            put_char(buf, bounds, sx, sy, badge, st);
        }
        (2, 1) => {
            if is_selected {
                let st = Style::default()
                    .fg(Theme::BG_VOID)
                    .bg(Theme::GOLD)
                    .add_modifier(Modifier::BOLD);
                put_char(buf, bounds, sx, sy, badge, st);
                put_char(
                    buf,
                    bounds,
                    sx + 1,
                    sy,
                    if sub_icon == ' ' { '<' } else { sub_icon },
                    st,
                );
            } else {
                put_char(buf, bounds, sx, sy, badge, base_style);
                let second = if sub_icon != ' ' {
                    sub_icon
                } else if on_route {
                    g.route_dot
                } else {
                    ' '
                };
                put_char(buf, bounds, sx + 1, sy, second, sel_border);
            }
        }
        _ => {
            // 4x2 rich tactical room card!
            let left_b = if is_selected {
                '['
            } else if on_route {
                '('
            } else {
                ' '
            };
            let right_b = if is_selected {
                ']'
            } else if on_route {
                ')'
            } else {
                ' '
            };

            let top_bg = if is_selected { Theme::GOLD } else { bg };
            let top_fg = if is_selected { Theme::BG_VOID } else { fg };
            let top_style = Style::default()
                .fg(top_fg)
                .bg(top_bg)
                .add_modifier(Modifier::BOLD);

            put_char(buf, bounds, sx, sy, left_b, top_style);
            put_char(buf, bounds, sx + 1, sy, badge, top_style);
            put_char(
                buf,
                bounds,
                sx + 2,
                sy,
                if sub_icon == ' ' {
                    if is_player { area.room_badge() } else { ' ' }
                } else {
                    sub_icon
                },
                top_style,
            );
            put_char(buf, bounds, sx + 3, sy, right_b, top_style);

            // Second row: subtle knowledge bar or selection underline
            let (k_char, k_fg) = if is_selected {
                ('═', Theme::GOLD)
            } else if on_route {
                ('─', Theme::ROUTE_GOLD)
            } else {
                match area.knowledge {
                    Knowledge::Visited => ('·', Theme::DIM),
                    Knowledge::Scouted => ('─', Theme::CYAN),
                    Knowledge::Unexplored => (' ', Theme::DIM),
                    Knowledge::Hidden => ('·', Theme::AMETHYST),
                }
            };
            let bot_style = Style::default().fg(k_fg).bg(Theme::BG_PANEL);
            for dx in 0..4 {
                let ch = if is_selected && dx == 0 {
                    '╘'
                } else if is_selected && dx == 3 {
                    '╛'
                } else {
                    k_char
                };
                put_char(buf, bounds, sx + dx, sy + 1, ch, bot_style);
            }
        }
    }
}

fn room_colors(area: &Area, tile: &Tile, is_player: bool, pulse_on: bool) -> (Color, Color) {
    if is_player {
        let fg = if pulse_on {
            Theme::EMERALD_BRIGHT
        } else {
            Theme::EMERALD
        };
        return (fg, Theme::EMERALD_BG);
    }
    if area.is_secret {
        return (Theme::AMETHYST, Theme::AMETHYST_BG);
    }
    if area.has_quest_target() {
        return (Theme::GOLD, Theme::GOLD_BG);
    }
    if area.has_battle() || tile.content.is_boss() {
        return (Theme::CRIMSON, Theme::CRIMSON_BG);
    }
    if tile.curio.is_some() {
        return (Theme::PARCHMENT, Theme::CYAN_BG);
    }
    if area.knowledge == Knowledge::Visited {
        return (Theme::MUTED, Theme::BG_ELEVATED);
    }
    (Theme::CYAN, Theme::CYAN_BG)
}
