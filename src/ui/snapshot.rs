use std::collections::BTreeMap;
use std::io::{self, Write};

use crate::game::catalog::{CurioRisk, supply_name};
use crate::game::model::{AlertSeverity, AreaKind, ExpeditionSnapshot, TileContent};
use crate::ui::theme::Glyphs;

const RESET: &str = "\x1b[0m";
const BOLD: &str = "\x1b[1m";
const DIM: &str = "\x1b[2m";
const GOLD: &str = "\x1b[1;38;2;246;198;84m";
const CRIMSON: &str = "\x1b[1;38;2;229;82;95m";
const EMERALD: &str = "\x1b[1;38;2;82;222;146m";
const AMETHYST: &str = "\x1b[1;38;2;204;128;255m";
const CYAN: &str = "\x1b[1;38;2;112;196;232m";
const AMBER: &str = "\x1b[1;38;2;242;152;66m";
const COBALT: &str = "\x1b[1;38;2;104;164;255m";
const PARCHMENT: &str = "\x1b[38;2;235;225;204m";
const MUTED: &str = "\x1b[38;2;142;134;152m";

/// Render a rich, aspect-square ANSI expedition report to stdout (`--once` or non-TTY).
pub fn print_snapshot(snap: &ExpeditionSnapshot, ascii: bool) -> io::Result<()> {
    let mut out = io::BufWriter::new(io::stdout().lock());
    let g = Glyphs::for_mode(ascii);

    let rule = if ascii {
        "=".repeat(72)
    } else {
        "━".repeat(72)
    };

    writeln!(out, "{GOLD}{rule}{RESET}")?;
    writeln!(
        out,
        "{GOLD}  {} DARKEST DUNGEON MAP PEEKER  {MUTED}(只读战术透视){RESET}",
        g.crown
    )?;
    writeln!(out, "{GOLD}{rule}{RESET}")?;
    writeln!(
        out,
        "{MUTED}  存档来源 :{RESET} {PARCHMENT}{}{RESET}",
        snap.profile_dir.display()
    )?;
    writeln!(
        out,
        "{MUTED}  副本信息 :{RESET} {CYAN}{}{RESET} │ {} │ {}",
        snap.dungeon_name, snap.difficulty_name, snap.length_name
    )?;
    let goals = if snap.goal_ids.is_empty() {
        "-".to_string()
    } else {
        snap.goal_ids.join(", ")
    };
    writeln!(
        out,
        "{MUTED}  任务目标 :{RESET} {GOLD}{}{RESET} ({goals})",
        snap.quest_type_name
    )?;
    writeln!(
        out,
        "{MUTED}  当前位置 :{RESET} {EMERALD}{}{RESET} (入口: {}) │ 火把: {GOLD}{:.0}/100 ({}){RESET}",
        snap.in_area,
        snap.entrance_id,
        snap.torchlight,
        snap.torch_band().label_zh()
    )?;

    if !snap.party.is_empty() {
        let party_str = snap
            .party
            .iter()
            .map(|h| {
                let hp = h.hp.map(|v| format!("{v:.0}")).unwrap_or_else(|| "?".into());
                let st = h
                    .stress
                    .map(|v| format!("{v:.0}"))
                    .unwrap_or_else(|| "?".into());
                format!("{}({} HP:{hp} 压:{st})", h.name, h.class_zh)
            })
            .collect::<Vec<_>>()
            .join(" / ");
        writeln!(out, "{MUTED}  出战队伍 :{RESET} {PARCHMENT}{party_str}{RESET}")?;
    }

    if !snap.supplies.is_empty() {
        let sup_str = snap
            .supplies
            .values()
            .map(|s| format!("{}×{}", s.name_zh, s.amount))
            .collect::<Vec<_>>()
            .join(", ");
        writeln!(out, "{MUTED}  背包补给 :{RESET} {PARCHMENT}{sup_str}{RESET}")?;
    }

    if !snap.alerts.is_empty() {
        writeln!(out)?;
        writeln!(out, "{CRIMSON}【战术预警】{RESET}")?;
        for alert in &snap.alerts {
            let col = match alert.severity {
                AlertSeverity::Critical => CRIMSON,
                AlertSeverity::Warning => AMBER,
                AlertSeverity::Info => AMETHYST,
            };
            writeln!(out, "  {col}⚠ {}{RESET}", alert.message)?;
        }
    }

    // Aspect-square 2-col spatial ASCII/Unicode map
    writeln!(out)?;
    writeln!(out, "{GOLD}【全图透视】{RESET}")?;
    let mut grid: BTreeMap<(i32, i32), (String, &'static str)> = BTreeMap::new();

    for area in snap.map.areas.values() {
        let horiz = if area.tiles.len() >= 2 {
            let f = &area.tiles[0];
            let l = area.tiles.last().unwrap();
            (l.gx - f.gx).abs() >= (l.gy - f.gy).abs()
        } else {
            true
        };
        for tile in &area.tiles {
            let (cell, col) = if area.kind == AreaKind::Room {
                if area.id == snap.in_area {
                    (format!("{} ", g.player), EMERALD)
                } else if area.is_secret {
                    (format!("{}{}", g.secret_room, g.secret_door), AMETHYST)
                } else {
                    let b = area.room_badge();
                    if area.has_quest_target() {
                        (format!("{b}{}", g.quest), GOLD)
                    } else if area.has_boss() {
                        (format!("{b}{}", g.boss), CRIMSON)
                    } else if area.has_battle() {
                        (format!("{b}{}", g.battle), CRIMSON)
                    } else if tile.curio.is_some() {
                        (format!("{b}{}", g.curio), PARCHMENT)
                    } else {
                        (format!("{b} "), CYAN)
                    }
                }
            } else if area.id == snap.in_area && snap.in_tile_index == Some(tile.index) {
                (format!("{} ", g.player), EMERALD)
            } else {
                match tile.content {
                    TileContent::SecretEntrance => (format!("{} ", g.secret_door), AMETHYST),
                    TileContent::Battle | TileContent::BossBattle => {
                        (format!("{} ", g.battle), CRIMSON)
                    }
                    TileContent::Trap => (format!("{} ", g.trap), AMBER),
                    TileContent::Obstacle => (format!("{} ", g.obstacle), CRIMSON),
                    TileContent::HungerCheck => (format!("{} ", g.hunger), COBALT),
                    TileContent::Curio => {
                        if let Some(c) = &tile.curio {
                            if c.is_quest {
                                (format!("{} ", g.quest), GOLD)
                            } else if c.risk == CurioRisk::Danger {
                                (format!("{} ", g.danger_curio), CRIMSON)
                            } else {
                                (format!("{} ", g.curio), PARCHMENT)
                            }
                        } else {
                            (format!("{} ", g.curio), MUTED)
                        }
                    }
                    _ => {
                        let rail = if horiz { g.empty_h } else { g.empty_v };
                        (format!("{rail} "), DIM)
                    }
                }
            };
            grid.insert((tile.gx, tile.gy), (cell, col));
        }
    }

    for gy in 0..snap.map.height {
        let has_any = (0..snap.map.width).any(|gx| grid.contains_key(&(gx, gy)));
        if !has_any {
            continue;
        }
        write!(out, "  ")?;
        for gx in 0..snap.map.width {
            if let Some((sym, col)) = grid.get(&(gx, gy)) {
                write!(out, "{col}{sym}{RESET}")?;
            } else {
                write!(out, "  ")?;
            }
        }
        writeln!(out)?;
    }

    writeln!(out)?;
    writeln!(
        out,
        "  {MUTED}图例:{RESET} {EMERALD}{}{RESET}当前  {CYAN}A-Z{RESET}空房  {CRIMSON}A-Z{RESET}战斗房  {GOLD}{}{RESET}任务  {AMETHYST}{}/{}{RESET}隐藏  {CRIMSON}{}{RESET}战斗  {AMBER}{}{RESET}陷阱  {CRIMSON}{}{RESET}障碍  {COBALT}{}{RESET}饥饿  {PARCHMENT}{}{RESET}奇物",
        g.player, g.quest, g.secret_room, g.secret_door, g.battle, g.trap, g.obstacle, g.hunger, g.curio
    )?;

    writeln!(out)?;
    writeln!(out, "{GOLD}【关键目标与统计】{RESET}")?;
    writeln!(
        out,
        "  战斗: 共 {} 场 (房间 {} + 走廊 {}) │ 陷阱: {} │ 障碍物: {} │ 饥饿检定: {} │ 探索: {}/{} 房",
        snap.stats.room_battles + snap.stats.corridor_battles,
        snap.stats.room_battles,
        snap.stats.corridor_battles,
        snap.stats.traps,
        snap.stats.obstacles,
        snap.stats.hunger_checks,
        snap.stats.visited_rooms,
        snap.stats.total_rooms
    )?;

    if !snap.stats.quest_objectives.is_empty() {
        writeln!(out, "  {GOLD}{} 任务目标位置:{RESET}", g.quest)?;
        for q in &snap.stats.quest_objectives {
            writeln!(out, "    - {}", q.summary)?;
        }
    }
    if !snap.stats.secret_locations.is_empty() {
        writeln!(out, "  {AMETHYST}{} 隐藏房间信息:{RESET}", g.secret_door)?;
        for s in &snap.stats.secret_locations {
            writeln!(out, "    - {}", s.summary)?;
        }
    }

    writeln!(out)?;
    writeln!(out, "{GOLD}【重点房间明细】{RESET}")?;
    for area in snap.map.rooms() {
        let Some(t) = area.tiles.first() else {
            continue;
        };
        if t.content == TileContent::Empty
            && t.curio.is_none()
            && area.id != snap.in_area
            && !area.is_entrance
            && !area.is_secret
        {
            continue;
        }
        let curio_str = t
            .curio
            .as_ref()
            .map(|c| {
                let sup_tag = c
                    .recommended_supply
                    .as_deref()
                    .map(|req| {
                        let have = snap.supply_count(req);
                        if have > 0 {
                            format!(" {EMERALD}[{} {}×{have}]{RESET}", g.ok, supply_name(req))
                        } else {
                            format!(" {CRIMSON}[{} 缺{}]{RESET}", g.missing, supply_name(req))
                        }
                    })
                    .unwrap_or_default();
                format!(" │ {} [{}]{sup_tag}", c.name, c.tip)
            })
            .unwrap_or_default();
        let tag = if area.id == snap.in_area {
            format!(" {EMERALD}← 当前{RESET}")
        } else if area.is_entrance {
            format!(" {CYAN}(入口){RESET}")
        } else {
            String::new()
        };
        writeln!(
            out,
            "  {BOLD}{:<5}{RESET} [{}] {}{curio_str}{tag}",
            area.id,
            area.knowledge.label_zh(),
            t.content.label_zh()
        )?;
    }

    writeln!(out)?;
    writeln!(out, "{GOLD}【走廊明细】{RESET}")?;
    for area in snap.map.corridors() {
        let ep = area
            .endpoints
            .as_ref()
            .map(|(a, b)| format!("{a}↔{b}"))
            .unwrap_or_default();
        let events: Vec<String> = area
            .tiles
            .iter()
            .filter_map(|t| {
                if t.content == TileContent::Empty && t.curio.is_none() {
                    return None;
                }
                if t.content == TileContent::SecretEntrance {
                    let tgt = t.door_to.as_deref().unwrap_or("sec0");
                    return Some(format!(
                        "{AMETHYST}{}:{}隐藏入口→{tgt}{RESET}",
                        t.key, g.secret_door
                    ));
                }
                if let Some(c) = &t.curio {
                    return Some(format!("{}:{}({})", t.key, c.name, c.tip));
                }
                Some(format!("{}:{}", t.key, t.content.label_zh()))
            })
            .collect();
        let ev_str = if events.is_empty() {
            format!("{DIM}空走廊{RESET}")
        } else {
            events.join(" , ")
        };
        writeln!(
            out,
            "  {BOLD}{:<5}{RESET} ({ep}) [{}]: {ev_str}",
            area.id,
            area.knowledge.label_zh()
        )?;
    }

    out.flush()
}
