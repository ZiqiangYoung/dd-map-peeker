use std::path::PathBuf;

use crate::game::demo::build_demo_expedition;
use crate::game::discovery::list_profiles;
use crate::game::model::{AreaKind, ExpeditionSnapshot, ObjectiveRef, ProfileCandidate};
use crate::game::pathfinder::{RoutePlan, compute_route};
use crate::ui::map_canvas::{MapTransform, ZoomLevel};
use crate::watcher::WatchEvent;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RightTab {
    Inspector,
    Objectives,
    Party,
    Curios,
}

impl RightTab {
    pub const ALL: [Self; 4] = [Self::Inspector, Self::Objectives, Self::Party, Self::Curios];

    pub fn title(self) -> &'static str {
        match self {
            Self::Inspector => "1 详情",
            Self::Objectives => "2 目标",
            Self::Party => "3 队伍",
            Self::Curios => "4 奇物",
        }
    }

    pub fn next(self) -> Self {
        match self {
            Self::Inspector => Self::Objectives,
            Self::Objectives => Self::Party,
            Self::Party => Self::Curios,
            Self::Curios => Self::Inspector,
        }
    }
}

#[derive(Debug, Clone)]
pub enum ViewStatus {
    Loading(PathBuf),
    Active(Box<ExpeditionSnapshot>),
    InTown(PathBuf),
    Error(String),
}

#[derive(Debug, Clone)]
pub enum ModalOverlay {
    Help,
    ProfilePicker {
        profiles: Vec<ProfileCandidate>,
        selected: usize,
    },
}

#[derive(Debug, Clone)]
pub enum SwitchTarget {
    Profile(PathBuf),
    Demo,
}

/// Complete Elm-style state for the interactive TUI.
pub struct AppState {
    pub status: ViewStatus,
    pub explicit_profile: Option<PathBuf>,
    pub selected_area: Option<String>,
    pub route: Option<RoutePlan>,
    pub tab: RightTab,
    pub zoom: ZoomLevel,
    pub pan_x: i32,
    pub pan_y: i32,
    pub side_scroll: u16,
    pub objective_cursor: usize,
    pub overlay: Option<ModalOverlay>,
    pub tick: u64,
    pub last_sync_tick: Option<u64>,
    pub toast: Option<(String, u64)>,
    pub map_transform: Option<MapTransform>,
    pub ascii: bool,
    pub should_quit: bool,
    pub pending_switch: Option<SwitchTarget>,
}

impl AppState {
    pub fn new(initial: ViewStatus, explicit_profile: Option<PathBuf>, ascii: bool) -> Self {
        let mut app = Self {
            status: initial,
            explicit_profile,
            selected_area: None,
            route: None,
            tab: RightTab::Inspector,
            zoom: ZoomLevel::Auto,
            pan_x: 0,
            pan_y: 0,
            side_scroll: 0,
            objective_cursor: 0,
            overlay: None,
            tick: 0,
            last_sync_tick: None,
            toast: None,
            map_transform: None,
            ascii,
            should_quit: false,
            pending_switch: None,
        };
        app.ensure_valid_selection();
        app
    }

    pub fn snapshot(&self) -> Option<&ExpeditionSnapshot> {
        match &self.status {
            ViewStatus::Active(s) => Some(s),
            _ => None,
        }
    }

    pub fn set_toast(&mut self, msg: impl Into<String>) {
        self.toast = Some((msg.into(), self.tick));
    }

    pub fn active_toast(&self) -> Option<&str> {
        let (msg, ts) = self.toast.as_ref()?;
        if self.tick.saturating_sub(*ts) < 20 {
            Some(msg.as_str())
        } else {
            None
        }
    }

    pub fn recently_synced(&self) -> bool {
        self.last_sync_tick
            .is_some_and(|t| self.tick.saturating_sub(t) < 12)
    }

    pub fn apply_watch_event(&mut self, ev: WatchEvent) {
        match ev {
            WatchEvent::Loaded(snap) => {
                let prev_area = self.selected_area.clone();
                let was_demo = self.snapshot().is_some_and(|s| s.is_demo);
                self.status = ViewStatus::Active(snap);
                self.last_sync_tick = Some(self.tick);
                if was_demo {
                    self.selected_area = None;
                } else {
                    self.selected_area = prev_area;
                }
                self.ensure_valid_selection();
                self.set_toast("存档已同步刷新");
            }
            WatchEvent::InTown(dir) => {
                self.status = ViewStatus::InTown(dir);
                self.selected_area = None;
                self.route = None;
            }
            WatchEvent::SyncError(msg) => {
                if self.snapshot().is_some() {
                    self.set_toast(format!("存档读取重试中: {msg}"));
                } else {
                    self.status = ViewStatus::Error(msg);
                }
            }
        }
    }

    pub fn enter_demo(&mut self) {
        let demo = build_demo_expedition();
        self.status = ViewStatus::Active(Box::new(demo));
        self.selected_area = None;
        self.pan_x = 0;
        self.pan_y = 0;
        self.zoom = ZoomLevel::Auto;
        self.ensure_valid_selection();
        self.set_toast("已进入内置演示远征 (按 P 可切换回本地 Steam 存档)");
    }

    pub fn ensure_valid_selection(&mut self) {
        let Some(snap) = self.snapshot() else {
            self.selected_area = None;
            self.route = None;
            return;
        };
        let valid = self
            .selected_area
            .as_ref()
            .is_some_and(|id| snap.map.areas.contains_key(id));
        if !valid {
            // Default selection: first quest objective (to showcase route!), else current area
            if let Some(obj) = snap.stats.quest_objectives.first() {
                self.selected_area = Some(obj.area_id.clone());
            } else if snap.map.areas.contains_key(&snap.in_area) {
                self.selected_area = Some(snap.in_area.clone());
            } else {
                self.selected_area = snap.map.areas.keys().next().cloned();
            }
        }
        self.recompute_route();
    }

    pub fn select_area(&mut self, area_id: String) {
        self.selected_area = Some(area_id);
        self.side_scroll = 0;
        self.recompute_route();
    }

    pub fn recompute_route(&mut self) {
        let Some(snap) = self.snapshot() else {
            self.route = None;
            return;
        };
        let Some(target) = self.selected_area.as_deref() else {
            self.route = None;
            return;
        };
        self.route = compute_route(&snap.map, &snap.in_area, target);
    }

    /// Move map cursor spatially in compass direction `(dx, dy)` where `dx/dy in {-1, 0, 1}`.
    pub fn move_cursor_spatial(&mut self, dx: i32, dy: i32) {
        let Some(snap) = self.snapshot() else {
            return;
        };
        let cur_id = self
            .selected_area
            .as_deref()
            .unwrap_or(snap.in_area.as_str());
        let Some(cur_area) = snap.map.area(cur_id) else {
            return;
        };
        let (cx, cy) = cur_area.center_pos();

        let mut best: Option<(i64, String)> = None;
        for area in snap.map.areas.values() {
            if area.id == cur_id {
                continue;
            }
            let (ax, ay) = area.center_pos();
            let vx = ax - cx;
            let vy = ay - cy;
            let dot = vx * dx + vy * dy;
            if dot <= 0 {
                continue;
            }
            // Perpendicular distance penalized heavily so navigation feels intuitive
            let perp = (vx * dy - vy * dx).abs();
            // Slight bonus for rooms when distance is nearly tied
            let kind_bias = if area.kind == AreaKind::Room { 0 } else { 1 };
            let score = (dot as i64) * 10 + (perp as i64) * 35 + kind_bias;
            if best.as_ref().is_none_or(|(b, _)| score < *b) {
                best = Some((score, area.id.clone()));
            }
        }

        if let Some((_, next_id)) = best {
            self.select_area(next_id);
        }
    }

    /// Cycle through notable areas (Quest -> Secret -> Battles -> Obstacles -> Curios).
    pub fn cycle_notable(&mut self, forward: bool) {
        let Some(snap) = self.snapshot() else {
            return;
        };
        let mut notable: Vec<String> = snap
            .map
            .areas
            .values()
            .filter(|a| a.is_notable())
            .map(|a| a.id.clone())
            .collect();
        if notable.is_empty() {
            return;
        }
        // Sort by tactical priority
        notable.sort_by_key(|id| {
            let a = &snap.map.areas[id];
            let prio = if a.has_quest_target() {
                0
            } else if a.is_secret || a.has_secret_entrance() {
                1
            } else if a.has_boss() {
                2
            } else if a.has_battle() {
                3
            } else if a.has_obstacle() {
                4
            } else if a.has_danger_curio() {
                5
            } else {
                6
            };
            (prio, id.clone())
        });

        let cur_idx = self
            .selected_area
            .as_ref()
            .and_then(|c| notable.iter().position(|x| x == c));
        let next_idx = match (cur_idx, forward) {
            (Some(i), true) => (i + 1) % notable.len(),
            (Some(i), false) => (i + notable.len() - 1) % notable.len(),
            (None, _) => 0,
        };
        self.select_area(notable[next_idx].clone());
    }

    pub fn jump_to_quest(&mut self) {
        let Some(snap) = self.snapshot() else {
            return;
        };
        let targets: Vec<String> = snap
            .stats
            .quest_objectives
            .iter()
            .map(|o| o.area_id.clone())
            .collect();
        if targets.is_empty() {
            self.set_toast("当前地图未检测到特定任务奇物（可能为探索/清理战斗任务）");
            return;
        }
        let next = self
            .selected_area
            .as_ref()
            .and_then(|c| targets.iter().position(|t| t == c))
            .map(|i| &targets[(i + 1) % targets.len()])
            .unwrap_or(&targets[0])
            .clone();
        self.select_area(next);
        self.tab = RightTab::Inspector;
    }

    pub fn jump_to_secret(&mut self) {
        let Some(snap) = self.snapshot() else {
            return;
        };
        let targets: Vec<String> = snap
            .stats
            .secret_locations
            .iter()
            .map(|o| o.area_id.clone())
            .collect();
        if targets.is_empty() {
            self.set_toast("本次远征未生成隐藏房间");
            return;
        }
        let next = self
            .selected_area
            .as_ref()
            .and_then(|c| targets.iter().position(|t| t == c))
            .map(|i| &targets[(i + 1) % targets.len()])
            .unwrap_or(&targets[0])
            .clone();
        self.select_area(next);
        self.tab = RightTab::Inspector;
    }

    pub fn center_on_player(&mut self) {
        self.pan_x = 0;
        self.pan_y = 0;
        if let Some(area) = self.snapshot().map(|s| s.in_area.clone()) {
            self.select_area(area);
        }
    }

    pub fn all_objectives(&self) -> Vec<ObjectiveRef> {
        let Some(snap) = self.snapshot() else {
            return Vec::new();
        };
        let mut all = Vec::new();
        all.extend(snap.stats.quest_objectives.iter().cloned());
        all.extend(snap.stats.secret_locations.iter().cloned());
        all.extend(snap.stats.danger_curios.iter().cloned());
        all.extend(snap.stats.obstacles_list.iter().cloned());
        all.extend(snap.stats.hunger_list.iter().cloned());
        all.extend(snap.stats.traps_list.iter().cloned());
        all
    }

    pub fn step_objective(&mut self, delta: isize) {
        let list = self.all_objectives();
        if list.is_empty() {
            return;
        }
        let len = list.len() as isize;
        let next = (self.objective_cursor as isize + delta).rem_euclid(len) as usize;
        self.objective_cursor = next;
        self.select_area(list[next].area_id.clone());
    }

    pub fn open_profile_picker(&mut self) {
        let profiles = list_profiles(self.explicit_profile.as_deref());
        self.overlay = Some(ModalOverlay::ProfilePicker {
            profiles,
            selected: 0,
        });
    }

    pub fn handle_map_click(&mut self, col: u16, row: u16) -> bool {
        let Some(tf) = self.map_transform else {
            return false;
        };
        let Some((gx, gy)) = tf.screen_to_grid(col, row) else {
            return false;
        };
        let Some(snap) = self.snapshot() else {
            return false;
        };
        // Exact tile hit first
        if let Some((aid, _)) = snap.map.coord_index.get(&(gx, gy)) {
            self.select_area(aid.clone());
            return true;
        }
        // Forgiving 1-unit neighbor hit for easier clicking
        let mut nearest: Option<(i32, String)> = None;
        for (&(tx, ty), (aid, _)) in &snap.map.coord_index {
            let d = (tx - gx).abs() + (ty - gy).abs();
            if d <= 1 && nearest.as_ref().is_none_or(|(best, _)| d < *best) {
                nearest = Some((d, aid.clone()));
            }
        }
        if let Some((_, aid)) = nearest {
            self.select_area(aid);
            return true;
        }
        false
    }
}
