//! Synthetic maps and an exhaustive reference based on individual tile walks.
//! Only the loot catalog and public planner inputs are shared with production.

use super::{
    Knowledge, MapNode, MapTopology, PartyPosition, PartyState, PlanFn, PlanMode, QuestGoal,
    RoutePlan, TileAction,
    TileContent::{self, *},
    TileRef,
    curio_loot::{CurioLoot, LootOption},
};
use std::cmp::Reverse;
use std::collections::BTreeMap;

pub(super) struct Raid {
    pub(super) map: MapTopology,
    pub(super) quest: QuestGoal,
    pub(super) position: PartyPosition,
    pub(super) party: PartyState,
}

pub(super) fn tile(i: usize) -> TileRef {
    TileRef {
        area_id: "test".into(),
        tile_index: i,
    }
}

pub(super) fn objective(i: usize) -> TileAction {
    TileAction::Objective { tile: tile(i) }
}

pub(super) fn loot(i: usize, supply: Option<&str>) -> TileAction {
    TileAction::Curio {
        tile: tile(i),
        supply: supply.map(str::to_owned),
    }
}

pub(super) fn path(plan: &RoutePlan) -> Vec<usize> {
    plan.path.iter().map(|t| t.tile_index).collect()
}

impl Raid {
    // Nodes default to corridors and the party starts without supplies.
    pub(super) fn new(contents: &[TileContent], edges: &[(usize, usize)]) -> Self {
        let nodes = contents
            .iter()
            .enumerate()
            .map(|(i, &content)| MapNode {
                tile: tile(i),
                is_room: false,
                is_secret: false,
                is_entrance: i == 0,
                knowledge: Knowledge::Unexplored,
                content,
                is_boss: content.is_boss(),
                curio_id: None,
                curio_is_quest: false,
                curio_quest_supply: None,
                encounter_monster_ids: vec![],
            })
            .collect();
        let mut adj = vec![vec![]; contents.len()];
        for &(a, b) in edges {
            adj[a].push(b);
            adj[b].push(a);
        }
        Self {
            map: MapTopology { nodes, adj },
            quest: QuestGoal {
                dungeon_id: "crypts".into(),
                difficulty: 3,
                length: 1,
                quest_type: "gather".into(),
                goal_ids: vec![],
            },
            position: PartyPosition {
                current: Some(tile(0)),
                entrance_id: "test".into(),
                last_room_id: None,
                retreat_room: None,
            },
            party: PartyState {
                supplies: Default::default(),
                loot_slots: 0,
                in_battle: false,
                heroes: vec![],
            },
        }
    }

    pub(super) fn line(contents: &[TileContent]) -> Self {
        let edges: Vec<_> = (1..contents.len()).map(|i| (i - 1, i)).collect();
        Self::new(contents, &edges)
    }

    pub(super) fn curio(&mut self, i: usize, id: &str) {
        self.map.nodes[i].curio_id = Some(id.into());
    }

    pub(super) fn supply(&mut self, id: &str, count: i32) {
        self.party.supplies.insert(id.into(), count);
    }

    pub(super) fn run(&self, planner: PlanFn) -> Option<RoutePlan> {
        planner(&self.map, &self.quest, &self.position, &self.party)
    }
}

// Independent walk oracle for six-node gather maps. Node 0 is the
// start, node 5 is the sole objective, and no quest item is needed.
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

fn walks(map: &MapTopology, at: usize, mut walk: Walk, out: &mut Vec<Walk>) {
    walk.seen |= 1 << at;
    if walk.seen & (1 << 5) != 0 {
        out.push(walk);
    }
    // Beyond 2(n-1) traversals, edges outside a spanning tree of the walk
    // contain a cycle. Removing that cycle preserves connectivity and degree
    // parity, so an Euler walk with the same endpoints and visited set exists
    // with fewer steps and no more arrivals at any node.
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
    raid: &'a Raid,
    loot: CurioLoot,
    hazards: u8,
    obstacles: u8,
    minimum: usize,
    reachable: BTreeMap<u8, u8>,
}

impl<'a> Oracle<'a> {
    fn new(mode: PlanMode, raid: &'a Raid, routes: &[Walk]) -> Self {
        let mut hazards = 0;
        let mut obstacles = 0;
        for (i, n) in raid.map.nodes.iter().enumerate().skip(1) {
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
        // A full tree tour can reach every node in a baseline's
        // component. Union the observed walks instead of running BFS.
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
            loot: CurioLoot::new(&raid.map, &raid.quest, &raid.party),
            hazards,
            obstacles,
            minimum,
            reachable,
        }
    }

    fn score(&self, walk: Walk, picks: &Picks) -> Option<Metrics> {
        let Walk {
            seen,
            steps,
            room_visits,
        } = walk;
        let battles = seen & self.hazards;
        let count = battles.count_ones() as usize;
        if self.mode == PlanMode::BountyRaid {
            let contained = self.reachable.keys().any(|&m| m & battles == m);
            let enough = self.reachable.iter().any(|(&m, &reach)| {
                if contained && m & battles != m {
                    return false;
                }
                let units: usize = picks
                    .iter()
                    .filter(|(i, _)| reach & (1 << i) == 0)
                    .map(|(i, _)| 1 + usize::from(self.raid.map.nodes[*i].is_room))
                    .sum();
                units >= 2 * (count - self.minimum)
            });
            if !enough {
                return None;
            }
        } else if count != self.minimum {
            return None;
        }
        // Count complete assignments independently of the planner's slot tracking.
        let stock = &self.raid.party.supplies;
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
            room_visits: (self.mode == PlanMode::FastestQuest).then_some(room_visits),
            heirlooms: Reverse(heirlooms),
            wealth: Reverse(wealth),
            hazards: count,
            steps,
            obstacles,
            supplies: spent + used,
        })
    }

    fn assignments(&self, walk: Walk, i: usize, picks: &mut Picks, best: &mut Option<Metrics>) {
        if i == self.raid.map.nodes.len() {
            if let Some(metrics) = self.score(walk, picks)
                && best.as_ref().is_none_or(|prev| &metrics < prev)
            {
                *best = Some(metrics);
            }
            return;
        }
        self.assignments(walk, i + 1, picks, best);
        if walk.seen & (1 << i) != 0 {
            for &choice in self.loot.options(&self.raid.map.nodes[i]) {
                picks.push((i, choice));
                self.assignments(walk, i + 1, picks, best);
                picks.pop();
            }
        }
    }

    fn planner_metrics(&self) -> Metrics {
        let plan = self
            .raid
            .run(self.mode.planner())
            .expect("reachable gather goal");
        let route = path(&plan);
        assert_eq!(route[0], 0);
        assert!(
            route
                .windows(2)
                .all(|w| self.raid.map.adj[w[0]].contains(&w[1]))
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
            if let TileAction::Curio { tile, supply } = action {
                let i = tile.tile_index;
                assert!(route.contains(&i) && !picks.iter().any(|&(j, _)| i == j));
                let choice = self
                    .loot
                    .options(&self.raid.map.nodes[i])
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
                .filter(|&&i| self.raid.map.nodes[i].is_room)
                .count(),
        };
        self.score(walk, &picks)
            .expect("planner returned an infeasible walk")
    }
}

/// Three cyclic graphs, eight pairs of branch contents and four inventories
/// per room layout. Each walk retains its own length even on repeated visits.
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
                        raid.map.nodes[i].is_room = true;
                    }
                    raid.supply("skeleton_key", keys);
                    raid.supply("shovel", shovels);
                    raid.supply("antivenom", antivenom);
                    let mut routes = Vec::new();
                    walks(&raid.map, 0, Walk::default(), &mut routes);
                    let oracle = Oracle::new(mode, &raid, &routes);
                    let mut best = None;
                    let mut picks = Picks::new();
                    for walk in routes {
                        oracle.assignments(walk, 0, &mut picks, &mut best);
                    }
                    assert_eq!(
                        oracle.planner_metrics(),
                        best.unwrap(),
                        "{mode:?} chord {chord:?}, rooms {rooms:?}, branches {left:?}/{cabinet:?} and {right:?}/{chest:?}, keys {keys}, shovels {shovels}, antivenom {antivenom}"
                    );
                    cases += 1;
                }
            }
        }
    }
    cases
}

// The two minimum-threat modes must recognize the same objectives.
pub(super) fn check_gather_and_activate(planner: PlanFn) {
    let mut raid = Raid::line(&[Empty, Curio, Curio, QuestRoom, BattleAndQuestCurio]);
    raid.curio(1, "cc_hive");
    raid.curio(2, "cc_hive_quest");
    raid.map.nodes[2].curio_is_quest = true;
    raid.map.nodes[2].curio_quest_supply = Some("torch".into());
    assert_eq!(
        raid.run(planner).unwrap().actions,
        [objective(2), objective(3), objective(4)]
    );

    raid.quest.quest_type = "activate".into();
    raid.supply("torch", 1);
    assert_eq!(
        raid.run(planner).unwrap().actions,
        [objective(2), objective(3), objective(4)]
    );
    raid.supply("torch", 2);
    assert_eq!(
        raid.run(planner).unwrap().actions,
        [
            loot(1, Some("torch")),
            objective(2),
            objective(3),
            objective(4)
        ]
    );
}

pub(super) fn check_cleanse_and_kill(planner: PlanFn) {
    let mut raid = Raid::line(&[Empty, Battle, Battle, BattleAndCurio, BossBattle, Empty]);
    raid.map.nodes[1].encounter_monster_ids = vec!["drowned_captain_B".into()];
    raid.map.nodes[5].encounter_monster_ids = vec!["drowned_captain_B".into()];
    for i in [2, 3, 4] {
        raid.map.nodes[i].is_room = true;
    }
    raid.map.nodes[2].is_secret = true;
    raid.curio(3, "crate");
    raid.quest.quest_type = "cleanse".into();
    assert_eq!(
        raid.run(planner).unwrap().actions,
        [objective(3), loot(3, None), objective(4)]
    );
    raid.quest.quest_type = "kill_boss".into();
    raid.quest.goal_ids = vec!["kill_drowned_crew".into()];
    assert_eq!(
        raid.run(planner).unwrap().actions,
        [objective(1), loot(3, None), objective(4)]
    );
}

pub(super) fn check_exploration(planner: PlanFn) {
    // The hidden transit room is never an objective. Of ten ordinary rooms,
    // the start and six visited rooms leave two new visits to reach 90%.
    let mut raid = Raid::line(&[EmptyRoom; 11]);
    raid.quest.quest_type = "explore".into();
    for (i, node) in raid.map.nodes.iter_mut().enumerate() {
        node.is_room = true;
        node.is_secret = i == 1;
        if (2..=7).contains(&i) {
            node.knowledge = Knowledge::Visited;
        }
    }
    raid.map.nodes[8].content = Curio;
    raid.curio(8, "crate");
    let plan = raid.run(planner).unwrap();
    assert_eq!(plan.actions, [objective(8), loot(8, None), objective(9)]);
    assert_eq!(plan.path.last(), Some(&tile(9)));

    // Nine ordinary rooms require all nine. The last one is disconnected.
    raid.map.nodes[2].is_room = false;
    raid.map.adj[9].retain(|&i| i != 10);
    raid.map.adj[10].clear();
    assert!(raid.run(planner).is_none());
}

pub(super) fn check_invalid_inputs(planner: PlanFn) {
    let disconnected = Raid::new(&[Empty, QuestRoom], &[]);
    assert!(disconnected.run(planner).is_none());
    let mut raid = Raid::line(&[Empty, QuestRoom]);
    raid.position.current = None;
    assert!(raid.run(planner).is_none());
    raid.position.current = Some(tile(99));
    assert!(raid.run(planner).is_none());
}
