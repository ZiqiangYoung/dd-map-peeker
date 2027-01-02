//! Synthetic raids and an independent walk oracle verifying planner optimality.

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};

use super::loot::{LootOption, LootTable, LootValue, crimson_court};
use super::problem::{Problem, TileSpec};
use super::{PlanMode, RoutePlan, TileAction};
use crate::data::GameData;
use crate::expedition::demo::build_demo;
use crate::expedition::{
    Knowledge,
    TileContent::{self, *},
    TilePos,
};

pub(super) struct Raid<'a> {
    pub nodes: Vec<TileSpec<'a>>,
    adj: Vec<Vec<usize>>,
    pub quest_type: &'a str,
    pub goal_ids: Vec<String>,
    pub start: Option<usize>,
    supplies: BTreeMap<&'a str, i32>,
}

pub(super) fn tile(i: usize) -> TilePos {
    TilePos {
        area: "test".into(),
        tile: i,
    }
}

pub(super) fn objective(i: usize) -> TileAction {
    TileAction::Objective { pos: tile(i) }
}

pub(super) fn loot(i: usize, supply: Option<&str>) -> TileAction {
    TileAction::Curio {
        pos: tile(i),
        supply: supply.map(str::to_owned),
    }
}

pub(super) fn path(plan: &RoutePlan) -> Vec<usize> {
    plan.path.iter().map(|t| t.tile).collect()
}

impl<'a> Raid<'a> {
    pub(super) fn new(contents: &[TileContent], edges: &[(usize, usize)]) -> Self {
        let nodes = contents
            .iter()
            .enumerate()
            .map(|(i, &content)| TileSpec {
                area_id: "test",
                tile_index: i,
                is_room: false,
                is_secret: false,
                knowledge: Knowledge::Unexplored,
                content,
                is_boss: content.is_boss(),
                curio_id: None,
                curio_is_quest: false,
                curio_quest_supply: None,
                encounter_monster_ids: &[],
            })
            .collect();
        let mut adj = vec![vec![]; contents.len()];
        for &(a, b) in edges {
            adj[a].push(b);
            adj[b].push(a);
        }
        Self {
            nodes,
            adj,
            quest_type: "gather",
            goal_ids: vec![],
            start: Some(0),
            supplies: BTreeMap::new(),
        }
    }

    pub(super) fn curio(&mut self, i: usize, id: &'a str) {
        self.nodes[i].curio_id = Some(id);
    }

    pub(super) fn supply(&mut self, id: &'a str, count: i32) {
        self.supplies.insert(id, count);
    }

    fn loot_table(&self) -> LootTable {
        let blood = self.supplies.get("the_blood").copied().unwrap_or_default();
        let court = crimson_court(
            "crypts",
            blood,
            self.nodes.iter().filter_map(|n| n.curio_id),
        );
        LootTable::new("crypts", 3, court)
    }

    pub(super) fn problem(&self) -> Option<Problem> {
        Problem::compile(
            &self.nodes,
            self.adj.clone(),
            self.start?,
            self.quest_type,
            &self.goal_ids,
            self.supplies.clone(),
            &self.loot_table(),
        )
    }

    pub(super) fn run(&self, mode: PlanMode) -> Option<RoutePlan> {
        Some(mode.solve(&self.problem()?))
    }
}

#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Metrics {
    hand_digs: usize,
    room_visits: Option<usize>,
    heirlooms: Reverse<i64>,
    wealth: Reverse<i64>,
    hazards: usize,
    steps: usize,
    obstacles: usize,
    supplies: usize,
}
type Picks = Vec<(usize, LootOption)>;

#[derive(Clone, Copy, Default)]
struct Walk {
    seen: u8,
    steps: usize,
    room_visits: usize,
}

fn walks(map: &Raid, at: usize, mut walk: Walk, out: &mut Vec<Walk>) {
    walk.seen |= 1 << at;
    if walk.seen & (1 << 5) != 0 {
        out.push(walk);
    }
    if walk.steps < 2 * (map.nodes.len() - 1) {
        for &next in &map.adj[at] {
            walks(
                map,
                next,
                Walk {
                    seen: walk.seen,
                    steps: walk.steps + 1,
                    room_visits: walk.room_visits + usize::from(map.nodes[next].is_room),
                },
                out,
            );
        }
    }
}

struct Oracle<'a> {
    mode: PlanMode,
    raid: &'a Raid<'a>,
    loot: LootTable,
    hazards: u8,
    obstacles: u8,
    minimum: usize,
    reachable: BTreeMap<u8, u8>,
}

impl<'a> Oracle<'a> {
    fn new(mode: PlanMode, raid: &'a Raid<'a>, routes: &[Walk]) -> Self {
        let mut hazards = 0;
        let mut obstacles = 0;
        for (i, n) in raid.nodes.iter().enumerate().skip(1) {
            if n.content.has_battle()
                || (n.content == Trap
                    && matches!(n.knowledge, Knowledge::Hidden | Knowledge::Unexplored))
            {
                hazards |= 1 << i;
            }
            if n.content == Obstacle {
                obstacles |= 1 << i;
            }
        }
        let minimum = routes
            .iter()
            .map(|walk| (walk.seen & hazards).count_ones() as usize)
            .min()
            .unwrap();
        let mut reachable = BTreeMap::new();
        for &Walk { seen, .. } in routes {
            let battles = seen & hazards;
            if battles.count_ones() as usize == minimum {
                *reachable.entry(battles).or_default() |= seen;
            }
        }
        Self {
            mode,
            raid,
            loot: raid.loot_table(),
            hazards,
            obstacles,
            minimum,
            reachable,
        }
    }

    fn options(&self, i: usize) -> &[LootOption] {
        let tile = &self.raid.nodes[i];
        self.loot
            .tile_options(tile.content, tile.curio_id, tile.curio_is_quest)
    }

    fn score(&self, walk: Walk, picks: &Picks) -> Option<Metrics> {
        let Walk {
            seen,
            steps,
            room_visits,
        } = walk;
        let battles = seen & self.hazards;
        let count = battles.count_ones() as usize;
        if self.mode == PlanMode::Bounty {
            let contained = self.reachable.keys().any(|&m| m & battles == m);
            let enough = self.reachable.iter().any(|(&m, &reach)| {
                if contained && m & battles != m {
                    return false;
                }
                let units: usize = picks
                    .iter()
                    .filter(|(i, _)| reach & (1 << i) == 0)
                    .map(|(i, _)| 1 + usize::from(self.raid.nodes[*i].is_room))
                    .sum();
                units >= 2 * (count - self.minimum)
            });
            if !enough {
                return None;
            }
        } else if count != self.minimum {
            return None;
        }
        let stock = &self.raid.supplies;
        let (mut heirlooms, mut wealth, mut spent) = (0, 0, 0);
        let mut shovels = stock.get("shovel").copied().unwrap_or_default() as usize;
        for (_, choice) in picks {
            if let Some(id) = choice.supply {
                let needed = picks
                    .iter()
                    .filter(|(_, item)| item.supply == Some(id))
                    .count();
                if needed > *stock.get(id)? as usize {
                    return None;
                }
                spent += 1;
                if id == "shovel" {
                    shovels -= 1;
                }
            }
            heirlooms += choice.value.heirloom;
            wealth += choice.value.wealth;
        }
        let obstacles = (seen & self.obstacles).count_ones() as usize;
        let used = obstacles.min(shovels);
        Some(Metrics {
            hand_digs: obstacles - used,
            room_visits: (self.mode == PlanMode::Fastest).then_some(room_visits),
            heirlooms: Reverse(heirlooms),
            wealth: Reverse(wealth),
            hazards: count,
            steps,
            obstacles,
            supplies: spent + used,
        })
    }

    fn assignments(&self, walk: Walk, i: usize, picks: &mut Picks, best: &mut Option<Metrics>) {
        if i == self.raid.nodes.len() {
            if let Some(metrics) = self.score(walk, picks)
                && best.as_ref().is_none_or(|prev| &metrics < prev)
            {
                *best = Some(metrics);
            }
            return;
        }
        self.assignments(walk, i + 1, picks, best);
        if walk.seen & (1 << i) != 0 {
            for &choice in self.options(i) {
                picks.push((i, choice));
                self.assignments(walk, i + 1, picks, best);
                picks.pop();
            }
        }
    }

    fn planner_metrics(&self) -> Metrics {
        let plan = self.raid.run(self.mode).expect("reachable gather goal");
        let route = path(&plan);
        assert_eq!(route[0], 0);
        assert!(
            route
                .windows(2)
                .all(|w| self.raid.adj[w[0]].contains(&w[1]))
        );
        let seen = route.iter().fold(0u8, |mask, i| mask | (1 << i));
        assert!(route.contains(&5));
        assert_eq!(
            plan.actions
                .iter()
                .filter(|a| matches!(a, TileAction::Objective { .. }))
                .collect::<Vec<_>>(),
            [&objective(5)]
        );
        let mut picks = Picks::new();
        for action in plan.actions {
            if let TileAction::Curio { pos, supply } = action {
                let i = pos.tile;
                assert!(route.contains(&i) && !picks.iter().any(|&(j, _)| i == j));
                let choice = self
                    .options(i)
                    .iter()
                    .find(|c| c.supply == supply.as_deref())
                    .expect("legal interaction");
                picks.push((i, *choice));
            }
        }
        let walk = Walk {
            seen,
            steps: route.len() - 1,
            room_visits: route
                .iter()
                .skip(1)
                .filter(|&&i| self.raid.nodes[i].is_room)
                .count(),
        };
        self.score(walk, &picks)
            .expect("planner returned an infeasible walk")
    }
}

pub(super) fn check_walk_oracle(mode: PlanMode, layouts: &[&[usize]]) -> usize {
    let ring = [(0, 1), (1, 2), (2, 5), (5, 4), (4, 3), (3, 0)];
    let mut cases = 0;
    for chord in [None, Some((2, 4)), Some((1, 3))] {
        let edges: Vec<_> = ring.into_iter().chain(chord).collect();
        for (left, cabinet, right, chest) in [
            (Battle, Curio, Trap, Curio),
            (Obstacle, Curio, Battle, Curio),
            (Trap, Curio, Obstacle, Curio),
            (Obstacle, Curio, Obstacle, Curio),
            (Empty, BattleAndCurio, Obstacle, Curio),
            (Obstacle, Curio, Empty, BattleAndCurio),
            (Trap, BattleAndCurio, Battle, Curio),
            (Empty, BattleAndCurio, Empty, BattleAndCurio),
        ] {
            for &rooms in layouts {
                for (keys, shovels, antivenom) in [(0, 0, 0), (1, 0, 0), (0, 1, 1), (1, 1, 1)] {
                    let mut raid =
                        Raid::new(&[Empty, left, cabinet, right, chest, QuestRoom], &edges);
                    raid.curio(2, "locked_display_cabinet");
                    raid.curio(4, "heirloom_chest");
                    for &i in rooms {
                        raid.nodes[i].is_room = true;
                    }
                    raid.supply("skeleton_key", keys);
                    raid.supply("shovel", shovels);
                    raid.supply("antivenom", antivenom);
                    let mut routes = Vec::new();
                    walks(&raid, 0, Walk::default(), &mut routes);
                    let oracle = Oracle::new(mode, &raid, &routes);
                    let mut best = None;
                    let mut picks = Picks::new();
                    for walk in routes {
                        oracle.assignments(walk, 0, &mut picks, &mut best);
                    }
                    assert_eq!(oracle.planner_metrics(), best.unwrap());
                    cases += 1;
                }
            }
        }
    }
    cases
}

#[test]
fn demo_tradeoffs_in_rooms_hazards_and_expected_loot() {
    let exp = build_demo(&GameData::offline());
    let problem = Problem::from_expedition(&exp).unwrap();
    let metrics = |mode: PlanMode| {
        let plan = mode.solve(&problem);
        let index = |pos: &TilePos| problem.nodes.iter().position(|n| &n.pos == pos).unwrap();
        let seen: BTreeSet<_> = plan.path.iter().map(index).collect();
        let rooms = seen.iter().filter(|&&i| problem.nodes[i].is_room).count();
        let hazards = problem.hazards.iter().filter(|i| seen.contains(i)).count();
        let mut total = LootValue::default();
        for action in &plan.actions {
            if let TileAction::Curio { pos, supply } = action {
                let node = index(pos);
                let curio = problem
                    .inventory
                    .curios
                    .iter()
                    .find(|c| c.node == node)
                    .unwrap();
                let (option, _) = curio
                    .options
                    .iter()
                    .find(|(option, _)| option.supply == supply.as_deref())
                    .expect("legal demo interaction");
                total = total + option.value;
            }
        }
        (rooms, hazards, total)
    };
    let (fast_rooms, fast_hazards, fast_loot) = metrics(PlanMode::Fastest);
    let (safe_rooms, safe_hazards, safe_loot) = metrics(PlanMode::Safe);
    let (bounty_rooms, bounty_hazards, bounty_loot) = metrics(PlanMode::Bounty);
    assert!(fast_rooms < safe_rooms && safe_rooms < bounty_rooms);
    assert_eq!(fast_hazards, safe_hazards);
    assert!(safe_hazards < bounty_hazards);
    assert!(fast_loot < safe_loot && safe_loot < bounty_loot);
    assert_eq!(
        [fast_loot, safe_loot, bounty_loot],
        [
            LootValue {
                heirloom: 3_937_500,
                wealth: 19_500_000
            },
            LootValue {
                heirloom: 11_812_500,
                wealth: 63_750_000
            },
            LootValue {
                heirloom: 32_812_500,
                wealth: 36_750_000
            },
        ]
    );
}
