use super::supply::Allocation;
use super::*;
use crate::game::graph::TileId;
use crate::game::hunger::{HungerSimState, simulate_path_hunger};
use std::collections::HashSet;

impl LootUnits {
    fn hundredths(value: i64) -> i64 {
        (value * 100 + Self::SCALE / 2) / Self::SCALE
    }

    fn to_expectation(self) -> LootExpectation {
        let count = |v| Self::hundredths(v) as f64 / 100.0;
        LootExpectation {
            heirloom: count(self.heirloom),
            wealth: count(self.wealth),
        }
    }

    fn format_hundredths(v: i64) -> String {
        if v % 100 == 0 {
            format!("{}", v / 100)
        } else if v % 10 == 0 {
            format!("{}.{}", v / 100, (v % 100) / 10)
        } else {
            format!("{}.{:02}", v / 100, v % 100)
        }
    }

    fn summary_parts(self) -> Vec<String> {
        let mut parts = Vec::new();
        for (label, val) in [("祖产", self.heirloom), ("金币宝石", self.wealth)] {
            let val = Self::hundredths(val);
            if val > 0 {
                parts.push(format!("{label} {}", Self::format_hundredths(val)));
            }
        }
        parts
    }
}

#[derive(Default, Debug, PartialEq, Eq)]
pub(super) struct RouteMetrics {
    pub battles: usize,
    pub obstacles: usize,
    pub traps: usize,
    pub unscouted_traps: usize,
    pub total_steps: usize,
    pub corridor_steps: usize,
    pub rooms_entered: usize,
    pub backtrack_steps: usize,
    pub turnaround_count: usize,
}

pub(super) type FastestLossKey = (usize, usize, usize, usize);

impl RouteMetrics {
    pub fn combat_hazards(&self) -> usize {
        self.battles + self.unscouted_traps
    }
    pub fn fastest_loss_key(&self) -> FastestLossKey {
        (
            self.combat_hazards(),
            self.obstacles,
            10 * self.total_steps + 2 * self.backtrack_steps,
            self.total_steps,
        )
    }
    pub fn route_rank(&self, total_routing_weight: i64, shovels: usize) -> i64 {
        let forward = self.total_steps - self.backtrack_steps;
        let digging =
            35 * self.obstacles.min(shovels) + 200 * self.obstacles.saturating_sub(shovels);
        total_routing_weight - (4 * forward + 5 * self.backtrack_steps + digging) as i64
    }
}

pub(super) struct RouteEvaluator<'a>(pub &'a PlannerContext<'a>);

impl RouteEvaluator<'_> {
    /// Check the actual stitched, trimmed path, independently of DP masks.
    pub fn evaluate(
        &self,
        path: &[usize],
        must: &[usize],
        choice: &[usize],
        choice_count: usize,
        ends: Option<&[usize]>,
    ) -> Option<RouteMetrics> {
        let last = *path.last()?;
        if ends.is_some_and(|allowed| !allowed.contains(&last)) {
            return None;
        }
        let mut visited = vec![false; self.0.nodes.len()];
        for &n in path {
            if n >= visited.len() {
                return None;
            }
            visited[n] = true;
        }
        if must.iter().any(|&n| n >= visited.len() || !visited[n]) {
            return None;
        }
        let mut choice_hits = HashSet::new();
        for &n in choice {
            if n < visited.len() && visited[n] {
                choice_hits.insert(n);
            }
        }
        if choice_hits.len() < choice_count
            || path
                .windows(2)
                .any(|p| !self.0.graph.adj[p[0]].contains(&p[1]))
        {
            return None;
        }
        Some(self.scan(path, |_, _, _| {}))
    }

    /// Emit movement flags only if the caller is building a report.
    fn scan(&self, path: &[usize], mut mark: impl FnMut(usize, bool, bool)) -> RouteMetrics {
        let ctx = self.0;
        let ids = &ctx.graph.nodes;
        let mut m = RouteMetrics {
            total_steps: path.len() - 1,
            ..Default::default()
        };
        let mut seen = vec![false; ids.len()];
        let (mut corridor, mut origin, mut direction) =
            infer_initial_corridor_traversal(ctx.snap, &ids[path[0]]);
        let mut retreat = false;
        for i in 1..path.len() {
            let n = path[i];
            let prev = ids[path[i - 1]];
            let cur = ids[n];
            let meta = &ctx.nodes[n];
            if !std::mem::replace(&mut seen[n], true) {
                m.battles += usize::from(meta.content.has_battle());
                m.traps += usize::from(meta.content == TileContent::Trap);
                m.unscouted_traps += usize::from(ctx.is_unscouted_trap(n));
                m.obstacles += usize::from(ctx.is_obstacle(n));
            }
            let mut turn = false;
            let back;
            if !cur.is_room {
                m.corridor_steps += 1;
                if prev.is_room && !ctx.nodes[path[i - 1]].is_secret {
                    corridor = Some(cur.area_id);
                    origin = Some(prev.area_id);
                    direction = None;
                    retreat = false;
                } else if !prev.is_room && prev.area_id == cur.area_id {
                    let dir = if cur.vec_pos > prev.vec_pos { 1 } else { -1 };
                    if *direction.get_or_insert(dir) != dir && !retreat {
                        turn = true;
                        retreat = true;
                    }
                }
                back = retreat;
            } else {
                m.rooms_entered += 1;
                if meta.is_secret {
                    // A side trip through a secret door preserves corridor state.
                    back = false;
                } else {
                    back = origin == Some(cur.area_id)
                        && corridor == Some(prev.area_id)
                        && !prev.is_room;
                    turn = back && !retreat;
                    corridor = None;
                    origin = None;
                    direction = None;
                    retreat = false;
                }
            }
            m.backtrack_steps += usize::from(back);
            m.turnaround_count += usize::from(turn);
            mark(i, back, turn);
        }
        m
    }
}

pub(super) struct RouteReport<'a> {
    pub ctx: &'a PlannerContext<'a>,
    pub mode: PlanMode,
    pub loc: &'a GameLocalization,
}

impl RouteReport<'_> {
    fn step(&self, node: usize) -> PlanStep {
        let id = self.ctx.graph.nodes[node];
        let tile = &self.ctx.snap.map.areas[id.area_id].tiles[id.vec_pos];
        PlanStep {
            area_id: id.area_id.to_owned(),
            tile_index: id.tile_index,
            mx: tile.mx,
            my: tile.my,
            gx: tile.gx,
            gy: tile.gy,
            is_room: id.is_room,
            is_backtrack: false,
            is_turnaround: false,
        }
    }

    pub fn build(
        &self,
        path: &[usize],
        alloc: &Allocation,
        quests: &QuestMap,
        quest_desc: &str,
        mut warnings: Vec<String>,
        minimum_hazards: usize,
    ) -> AutoRoutePlan {
        let ctx = self.ctx;
        let snap = ctx.snap;
        let loc = self.loc;
        let mode = self.mode;
        let mut steps: Vec<_> = path.iter().map(|&n| self.step(n)).collect();
        let metrics = RouteEvaluator(ctx).scan(path, |i, back, turn| {
            steps[i].is_backtrack = back;
            steps[i - 1].is_turnaround = turn;
        });
        let mut visited = HashSet::new();
        let mut waypoints = Vec::new();
        for (step_index, &n) in path.iter().enumerate() {
            if !visited.insert(n) {
                continue;
            }
            let meta = &ctx.nodes[n];
            let quest = quests.get(&n);
            let choice = alloc.chosen.get(&n);
            if quest.is_none() && choice.is_none() {
                continue;
            }
            let chosen = choice.and_then(|&(_, s)| s);
            let supply = quest
                .and_then(|q| q.recommended_supply.as_deref())
                .or(chosen);
            let name = supply.map(|s| loc.supply_name(s));
            let (kind, title, detail) = if let Some(q) = quest {
                let mut detail = q.detail.clone();
                if choice.is_some() {
                    detail.push_str(" · ");
                    detail.push_str(&chosen.map_or_else(
                        || "顺路搜刮".into(),
                        |s| format!("用{}", loc.supply_name(s)),
                    ));
                }
                (q.kind, q.title.clone(), detail)
            } else {
                let kind = if meta.content == TileContent::SecretTreasure || meta.is_secret {
                    WaypointKind::SecretTreasure
                } else if meta.profile.is_treasure {
                    WaypointKind::Treasure
                } else {
                    WaypointKind::Curio
                };
                let title = meta
                    .curio
                    .map_or_else(|| meta.content.label_zh().into(), |c| c.name.clone());
                let detail = name
                    .as_ref()
                    .map_or_else(|| "徒手".into(), |s| format!("用{s}"));
                (kind, title, detail)
            };
            let planned_curio_action =
                (kind == WaypointKind::Quest || choice.is_some()).then(|| match supply {
                    Some(s) => PlannedCurioAction::Supply {
                        supply_id: s.into(),
                    },
                    None => PlannedCurioAction::Bare,
                });
            let step = &steps[step_index];
            let (will_backtrack_after, return_room_id) =
                detect_post_stop_backtrack(&steps, step_index, meta.is_secret);
            waypoints.push(PlanWaypoint {
                order: waypoints.len() + 1,
                step_index,
                area_id: step.area_id.clone(),
                tile_index: step.tile_index,
                mx: step.mx,
                my: step.my,
                kind,
                title,
                detail,
                expected_loot: choice.map_or_else(LootExpectation::default, |(out, _)| {
                    out.loot.to_expectation()
                }),
                planned_curio_action,
                recommended_supply: supply.map(str::to_owned),
                recommended_supply_name: name,
                has_battle: step_index > 0 && meta.content.has_battle(),
                will_backtrack_after,
                return_room_id,
            });
        }
        let RouteMetrics {
            total_steps,
            corridor_steps,
            backtrack_steps,
            turnaround_count,
            rooms_entered,
            battles,
            obstacles,
            traps,
            unscouted_traps,
        } = metrics;
        let expected_units = alloc.expected_units;
        let shovels_stock = snap.supply_count("shovel").max(0) as usize;
        if obstacles > shovels_stock {
            let shovel_label = loc.supply_name("shovel");
            warnings.push(format!(
                "障碍 ×{obstacles}，背包仅 {shovels_stock} {shovel_label}"
            ));
        }

        // Hunger is for reporting only. A check can fire again on a later pass,
        // including a return to the starting tile.
        let hunger = simulate_path_hunger(
            HungerSimState::from_snapshot(snap),
            path.iter().map(|&id| {
                let n = ctx.graph.nodes[id];
                (n.area_id, n.is_room, ctx.nodes[id].content)
            }),
        );
        let hunger_checks = hunger.triggered_checks;
        let food_stock = snap.supply_count("food").max(0) as usize;
        if hunger_checks * 4 > food_stock {
            let food_label = loc.supply_name("food");
            warnings.push(format!(
                "饥饿 ×{hunger_checks} (需 {} {food_label})，仅剩 {food_stock}",
                hunger_checks * 4
            ));
        }

        let mut summary_parts = vec![
            quest_desc.to_string(),
            format!("{total_steps} 步"),
            format!("{battles} 战"),
        ];
        if unscouted_traps > 0 {
            summary_parts.push(format!("{unscouted_traps} 未侦查陷阱"));
        }
        summary_parts.extend(expected_units.summary_parts());
        if backtrack_steps > 0 {
            summary_parts.push(format!("折返 {backtrack_steps} 步"));
        }
        let summary = summary_parts.join(" · ");

        let start = &steps[0];
        AutoRoutePlan {
            mode,
            mode_name: mode.name_zh().into(),
            mode_tagline: mode.tagline_zh().into(),
            summary,
            completed: false,
            feasible: true,
            start_area: start.area_id.clone(),
            start_tile_index: start.tile_index,
            steps,
            waypoints,
            total_steps,
            corridor_steps,
            backtrack_steps,
            turnaround_count,
            rooms_entered,
            battles,
            extra_battles: if mode == PlanMode::BountyRaid {
                metrics.combat_hazards().saturating_sub(minimum_hazards)
            } else {
                0
            },
            obstacles,
            traps,
            unscouted_traps,
            hunger_checks,
            buffered_hunger_passes: hunger.suppressed_passes,
            curios_collected: alloc.chosen.len(),
            expected_loot: expected_units.to_expectation(),
            supplies_needed: alloc.usages(snap, loc),
            warnings,
        }
    }

    pub fn empty_plan(
        &self,
        start: usize,
        completed: bool,
        feasible: bool,
        summary: String,
        warnings: Vec<String>,
    ) -> AutoRoutePlan {
        let mut plan = self.build(
            &[start],
            &Allocation::default(),
            &QuestMap::new(),
            "",
            warnings,
            0,
        );
        plan.completed = completed;
        plan.feasible = feasible;
        plan.summary = summary;
        plan
    }
}

/// Infer corridor origin room and forward index direction (`+1` or `-1`) when planning starts inside a corridor.
fn infer_initial_corridor_traversal<'a>(
    snap: &'a ExpeditionSnapshot,
    start: &TileId<'a>,
) -> (Option<&'a str>, Option<&'a str>, Option<i32>) {
    if start.is_room {
        return (None, None, None);
    }
    let cur_corridor = Some(start.area_id);
    let Some(area) = snap.map.areas.get(start.area_id) else {
        return (cur_corridor, None, None);
    };

    let end_a = area
        .endpoints
        .as_ref()
        .map(|(a, _)| a.as_str())
        .or_else(|| area.tiles.first().and_then(|t| t.door_to.as_deref()))
        .filter(|s| !s.is_empty() && *s != "?");
    let end_b = area
        .endpoints
        .as_ref()
        .map(|(_, b)| b.as_str())
        .or_else(|| area.tiles.last().and_then(|t| t.door_to.as_deref()))
        .filter(|s| !s.is_empty() && *s != "?");

    if let Some(last_room) = snap.last_room_id.as_deref() {
        if end_a == Some(last_room) {
            return (cur_corridor, end_a, Some(1));
        }
        if end_b == Some(last_room) {
            return (cur_corridor, end_b, Some(-1));
        }
    }

    if area.reversed {
        return (cur_corridor, end_b, Some(-1));
    }

    if area.tiles.len() >= 2 {
        let first_visited = area
            .tiles
            .first()
            .is_some_and(|t| t.knowledge == Knowledge::Visited);
        let last_visited = area
            .tiles
            .last()
            .is_some_and(|t| t.knowledge == Knowledge::Visited);
        if last_visited && !first_visited {
            return (cur_corridor, end_b, Some(-1));
        }
        if first_visited && !last_visited {
            return (cur_corridor, end_a, Some(1));
        }
    }

    let at_far_end_unflagged_demo =
        snap.is_demo && area.tiles.len() > 1 && start.vec_pos + 1 == area.tiles.len();
    if at_far_end_unflagged_demo {
        (cur_corridor, None, None)
    } else {
        (cur_corridor, end_a, Some(1))
    }
}

/// Detect whether the party immediately backtracks mid-corridor to an origin room after `step_idx`.
fn detect_post_stop_backtrack(
    steps: &[PlanStep],
    step_idx: usize,
    is_secret: bool,
) -> (bool, Option<String>) {
    let Some(cur) = steps.get(step_idx) else {
        return (false, None);
    };
    let mut scan = step_idx + 1;
    // If stopping inside a secret room, first step exits back onto the corridor tile
    if cur.is_room && is_secret && scan < steps.len() {
        scan += 1;
    }
    if scan >= steps.len() || !steps[scan].is_backtrack {
        return (false, None);
    }
    while scan < steps.len() && steps[scan].is_backtrack {
        if steps[scan].is_room {
            return (true, Some(steps[scan].area_id.clone()));
        }
        scan += 1;
    }
    (true, None)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::demo::build_demo_expedition;

    fn quest(node: usize) -> QuestMap {
        QuestMap::from([(
            node,
            TargetSpec {
                kind: WaypointKind::Quest,
                title: "目标".into(),
                detail: String::new(),
                recommended_supply: None,
            },
        )])
    }

    #[test]
    fn canonical_indices_and_reversed_corridor_return_are_reported() {
        let mut snap = build_demo_expedition();
        snap.in_area = "cr_e".into();
        snap.last_room_id = Some("rm_f".into());
        let area = snap.map.areas.get_mut("cr_e").unwrap();
        area.reversed = true;
        area.tiles[5].index = 91;
        area.tiles[4].index = 99;
        let ctx = PlannerContext::new(&snap);
        let start = ctx.graph.node_at("cr_e", 5).unwrap();
        let target = start - 1;
        let end = ctx.graph.node_at("rm_f", 0).unwrap();
        let path = [start, target, start, end];
        let quests = quest(target);
        let metrics = RouteEvaluator(&ctx)
            .evaluate(&path, &[target], &[], 0, Some(&[end]))
            .unwrap();
        assert_eq!((metrics.turnaround_count, metrics.backtrack_steps), (1, 2));
        let loc = GameLocalization::fallback_only();
        let report = RouteReport {
            ctx: &ctx,
            mode: PlanMode::FastestQuest,
            loc: &loc,
        };
        let plan = report.build(&path, &Allocation::default(), &quests, "目标", vec![], 0);
        assert_eq!(plan.start_tile_index, 91);
        assert_eq!(plan.steps[1].tile_index, 99);
        assert!(plan.steps[1].is_turnaround && !plan.steps[1].is_backtrack);
        let w = &plan.waypoints[0];
        assert_eq!(w.tile_index, 99);
        assert!(w.will_backtrack_after);
        assert_eq!(w.return_room_id.as_deref(), Some("rm_f"));
        let empty = report.empty_plan(start, true, true, "完成".into(), vec![]);
        assert_eq!(empty.start_tile_index, 91);
        assert_eq!(empty.steps[0].tile_index, 91);
    }

    #[test]
    fn first_reentry_charges_once_and_final_constraints_are_checked() {
        let snap = build_demo_expedition();
        let mut ctx = PlannerContext::new(&snap);
        ctx.nodes[0].content = TileContent::Battle;
        ctx.nodes[1].content = TileContent::Trap;
        ctx.nodes[1].knowledge = Knowledge::Hidden;
        ctx.nodes[2].content = TileContent::Obstacle;
        let path = [0, 1, 2, 1, 0, 1, 2];
        let e = RouteEvaluator(&ctx);
        assert_eq!(e.evaluate(&[0, 1], &[1], &[], 0, None).unwrap().battles, 0);
        assert!(e.evaluate(&path, &[1], &[1, 3], 2, None).is_none());
        assert!(e.evaluate(&path, &[3], &[1, 2], 1, None).is_none());
        assert!(e.evaluate(&path, &[1], &[1, 2], 2, None).is_some());
        assert!(e.evaluate(&path, &[1], &[], 0, Some(&[0])).is_none());
        assert!(e.evaluate(&[0, 2], &[], &[], 0, None).is_none());
        let m = e.evaluate(&path, &[1], &[], 0, Some(&[2])).unwrap();
        assert_eq!(
            (m.battles, m.traps, m.unscouted_traps, m.obstacles),
            (1, 1, 1, 1)
        );
        assert_eq!(m.fastest_loss_key(), (2, 1, 60 + 2 * m.backtrack_steps, 6));
        assert_eq!(
            m.route_rank(1000, 0),
            1000 - 24 - m.backtrack_steps as i64 - 200
        );
        assert_eq!(m.route_rank(1000, 1) - m.route_rank(1000, 0), 165);
    }

    #[test]
    fn secret_room_preserves_origin_and_report_alone_simulates_hunger() {
        let mut snap = build_demo_expedition();
        snap.supplies.clear();
        snap.in_area = "rm_c".into();
        snap.map.areas.get_mut("cr_i").unwrap().tiles[2].content = TileContent::Obstacle;
        let ctx = PlannerContext::new(&snap);
        let start = ctx.graph.node_at("rm_c", 0).unwrap();
        let secret = ctx.graph.node_at("sec0", 0).unwrap();
        let mut path = ctx.graph.bfs(start).reconstruct_path(secret).unwrap();
        path.extend(path.clone().into_iter().rev().skip(1));
        let alloc = supply::allocate_path_interactions(
            &ctx,
            PlanMode::BountyRaid,
            &path,
            &QuestMap::new(),
            &[],
        );
        let report = RouteReport {
            ctx: &ctx,
            mode: PlanMode::BountyRaid,
            loc: &GameLocalization::fallback_only(),
        };
        let plan = report.build(&path, &alloc, &QuestMap::new(), "搜刮", vec![], 0);
        assert_eq!(plan.turnaround_count, 1);
        assert_eq!(plan.waypoints[0].area_id, "rm_c");
        assert!(!plan.waypoints[0].will_backtrack_after);
        let stop = plan.waypoints.iter().find(|w| w.area_id == "sec0").unwrap();
        assert!(stop.will_backtrack_after);
        assert_eq!(stop.return_room_id.as_deref(), Some("rm_c"));
        assert_eq!((plan.hunger_checks, plan.buffered_hunger_passes), (1, 1));
        assert_eq!(plan.obstacles, 1);
        assert!(plan.warnings.iter().any(|w| w.contains("饥饿 ×1")));
        assert!(plan.warnings.iter().any(|w| w.contains("障碍 ×1")));
    }
}
