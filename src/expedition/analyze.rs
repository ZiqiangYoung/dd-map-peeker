use std::collections::VecDeque;

use crate::data::curios::CurioRisk;
use crate::data::encounters::encounter_matches_kill_goal;
use crate::data::locale::Locale;

use super::{
    Alert, AlertSeverity, AreaKind, Expedition, HungerStatus, Knowledge, RoomProgress, TileContent,
    TileHunger, TilePos,
};

fn initial_room(exp: &Expedition) -> Option<&str> {
    let origin = exp.map.area(&exp.party_pos.area).and_then(|area| {
        let (a, b) = area.endpoints.as_ref()?;
        Some(if area.reversed { b } else { a })
    });
    [
        Some(&exp.party_pos.area),
        exp.retreat_room.as_ref(),
        exp.last_room.as_ref(),
        origin,
    ]
    .into_iter()
    .flatten()
    .find(|id| exp.map.area(id).is_some_and(|a| a.kind == AreaKind::Room))
    .map(String::as_str)
}

/// Minimum room entries in map area and tile order (0-1 BFS).
fn room_distances(exp: &Expedition) -> Vec<usize> {
    let graph = exp.map.tile_graph();
    if graph.tiles.is_empty() {
        return Vec::new();
    }
    let start = graph.party_node(exp).unwrap_or(0);
    let room_of = |node: usize| {
        let (area, _, _) = graph.tiles[node];
        (area.kind == AreaKind::Room).then_some(area.id.as_str())
    };

    let origin = initial_room(exp);
    let mut distances = vec![usize::MAX; graph.tiles.len()];
    distances[start] = 0;
    let mut queue = VecDeque::from([start]);
    while let Some(tile) = queue.pop_front() {
        let count = distances[tile];
        let current_room = room_of(tile);
        for &next in &graph.adj[tile] {
            let next_room = room_of(next);
            let charge = next_room.is_some()
                && next_room != current_room
                && (count > 0 || next_room != origin);
            let candidate = count + usize::from(charge);
            if candidate < distances[next] {
                distances[next] = candidate;
                if charge {
                    queue.push_back(next);
                } else {
                    queue.push_front(next);
                }
            }
        }
    }
    distances
}

/// Annotate each hunger tile independently with its minimum-room arrival buffer.
pub fn annotate_hunger(exp: &mut Expedition) {
    let distances = room_distances(exp);
    let tiles = exp.map.areas.values_mut().flat_map(|area| &mut area.tiles);
    for (tile, distance) in tiles.zip(distances) {
        tile.hunger = (tile.content == TileContent::HungerCheck).then(|| {
            let min_rooms = match distance {
                usize::MAX => 0,
                rooms => rooms,
            };
            let buffer_on_arrival = exp.hunger_buffer.saturating_sub(min_rooms as i32);
            let status = if buffer_on_arrival <= 0 {
                HungerStatus::Active
            } else {
                HungerStatus::Buffered
            };
            TileHunger {
                status,
                min_rooms,
                buffer_on_arrival,
            }
        });
    }
}

/// Recompute authoritative per-tile quest markers, hunger cooldowns, room progress,
/// and actionable tactical alerts (zero throwaway UI summary lists).
pub fn analyze_expedition(exp: &mut Expedition, loc: &Locale) {
    annotate_hunger(exp);

    let quest_kind = exp.quest.kind.clone();
    let goals = exp.quest.goals.clone();
    let is_cleanse = quest_kind == "cleanse";
    let is_kill = quest_kind.starts_with("kill_") || goals.iter().any(|g| g.starts_with("kill_"));

    let mut progress = RoomProgress::default();
    let mut obstacle_count = 0usize;
    let mut first_obstacle: Option<TilePos> = None;
    let mut secret_target: Option<TilePos> = None;
    let mut has_secret = false;
    let mut active_hunger_count = 0usize;
    let mut first_active_hunger: Option<TilePos> = None;
    let mut danger_count = 0usize;
    let mut first_danger: Option<TilePos> = None;

    for area in exp.map.areas.values_mut() {
        let is_room = area.kind == AreaKind::Room;
        if is_room && !area.is_secret {
            progress.total += 1;
            if area.knowledge == Knowledge::Visited {
                progress.visited += 1;
            }
        }
        if area.is_secret {
            has_secret = true;
            if secret_target.is_none() {
                secret_target = Some(TilePos::new(&area.id, 0));
            }
        }

        for (idx, tile) in area.tiles.iter_mut().enumerate() {
            let curio_is_quest = tile.curio.as_ref().is_some_and(|c| c.is_quest);
            let boss_match = tile.is_boss_battle()
                || (tile.content.has_battle()
                    && tile
                        .encounter
                        .as_ref()
                        .is_some_and(|e| encounter_matches_kill_goal(&e.monster_ids, &goals)));
            tile.is_quest_target = tile.content.is_quest_content()
                || curio_is_quest
                || (is_kill && boss_match)
                || (is_cleanse && is_room && !area.is_secret && tile.content.has_battle());

            if tile.content == TileContent::Obstacle {
                obstacle_count += 1;
                if first_obstacle.is_none() {
                    first_obstacle = Some(TilePos::new(&area.id, idx));
                }
            }
            if tile.content == TileContent::SecretEntrance {
                has_secret = true;
                // Prefer the corridor secret door over `sec0` so clicking the alert guides the player to the entrance.
                secret_target = Some(TilePos::new(&area.id, idx));
            }
            if tile.is_active_hunger() {
                active_hunger_count += 1;
                if first_active_hunger.is_none() {
                    first_active_hunger = Some(TilePos::new(&area.id, idx));
                }
            }
            if tile
                .curio
                .as_ref()
                .is_some_and(|c| c.risk == CurioRisk::Danger)
            {
                danger_count += 1;
                if first_danger.is_none() {
                    first_danger = Some(TilePos::new(&area.id, idx));
                }
            }
        }
    }

    let mut alerts = Vec::new();
    let shovel_label = loc.supply_name("shovel");
    let key_label = loc.supply_name("skeleton_key");
    let food_label = loc.supply_name("food");

    let shovels = exp.supply_count("shovel");
    if obstacle_count > 0 && (shovels as usize) < obstacle_count {
        alerts.push(Alert {
            severity: AlertSeverity::Critical,
            chip: format!("{shovel_label}短缺 ({shovels}/{obstacle_count})"),
            detail: format!(
                "{shovel_label}短缺！图上还有 {obstacle_count} 处障碍物，背包仅剩 {shovels} 把{shovel_label}"
            ),
            target: first_obstacle,
        });
    }

    let keys = exp.supply_count("skeleton_key");
    if has_secret {
        if keys <= 0 {
            alerts.push(Alert {
                severity: AlertSeverity::Warning,
                chip: format!("有隐藏房 · 缺{key_label}"),
                detail: format!("本图存在隐藏房间，但背包缺少{key_label}（开箱将错失珍稀宝石）"),
                target: secret_target,
            });
        } else {
            alerts.push(Alert {
                severity: AlertSeverity::Info,
                chip: format!("隐藏房 ({key_label}×{keys})"),
                detail: format!("已定位隐藏房间，背包备有 {keys} 把{key_label}，请预留 1 把！"),
                target: secret_target,
            });
        }
    }

    let food = exp.supply_count("food");
    let needed_food = active_hunger_count * 4;
    if active_hunger_count > 0 && (food as usize) < needed_food {
        alerts.push(Alert {
            severity: AlertSeverity::Warning,
            chip: format!("{food_label}偏少 (剩{food}/需{needed_food})"),
            detail: format!(
                "{food_label}预警！图上有 {active_hunger_count} 处会触发的饥饿点（约需 {needed_food} 份{food_label}），当前剩余 {food} 份"
            ),
            target: first_active_hunger,
        });
    }

    if danger_count > 0 {
        let example = loc.curio_name("shamblers_altar");
        alerts.push(Alert {
            severity: AlertSeverity::Warning,
            chip: format!("高危奇物 ×{danger_count} ({example})"),
            detail: format!("发现 {danger_count} 处高危奇物（如{example}），互动前请核对！"),
            target: first_danger,
        });
    }

    exp.progress = progress;
    exp.alerts = alerts;
}
