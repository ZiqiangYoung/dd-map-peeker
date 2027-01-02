//! Compile snapshot data into a feasible quest, retaining only what the solvers use.

use std::collections::BTreeMap;

use super::loot::{LootOption, LootTable, crimson_court};
use super::search::{MinSet, Tree, combinations, subsets};
use super::{RoutePlan, TileAction, TileRef};
use crate::game::mash::encounter_matches_kill_goal;
use crate::game::model::{AreaKind, ExpeditionSnapshot, Knowledge, TileContent};

pub(super) struct TileSpec<'a> {
    pub area_id: &'a str,
    pub tile_index: usize,
    pub is_room: bool,
    pub is_secret: bool,
    pub knowledge: Knowledge,
    pub content: TileContent,
    pub is_boss: bool,
    pub curio_id: Option<&'a str>,
    pub curio_is_quest: bool,
    pub curio_quest_supply: Option<&'a str>,
    pub encounter_monster_ids: &'a [String],
}

pub(super) struct Node {
    pub tile: TileRef,
    pub is_room: bool,
}

enum Goal {
    Targets(Vec<usize>),
    Explore {
        candidates: Vec<usize>,
        needed: usize,
    },
}

impl Goal {
    fn recognize(tiles: &[TileSpec], start: usize, quest_type: &str, goal_ids: &[String]) -> Self {
        let select = |predicate: &dyn Fn(&TileSpec) -> bool| {
            tiles
                .iter()
                .enumerate()
                .filter_map(|(i, n)| predicate(n).then_some(i))
                .collect::<Vec<_>>()
        };
        let quest_tiles = || select(&|n| n.content.is_quest_content() || n.curio_is_quest);
        let bosses = || {
            select(&|n| {
                n.is_boss
                    || (n.content.has_battle()
                        && encounter_matches_kill_goal(n.encounter_monster_ids, goal_ids))
            })
        };
        let explore = || {
            let mut candidates = select(&|n| n.is_room && !n.is_secret);
            let total = candidates.len();
            candidates.retain(|&i| i != start && tiles[i].knowledge != Knowledge::Visited);
            let needed = (total * 9)
                .div_ceil(10)
                .saturating_sub(total - candidates.len());
            Self::Explore { candidates, needed }
        };
        match quest_type {
            kind if kind.starts_with("kill_") => Self::Targets(bosses()),
            "cleanse" => Self::Targets(select(&|n| {
                n.is_room && !n.is_secret && n.content.has_battle()
            })),
            "gather" | "activate" => Self::Targets(quest_tiles()),
            "explore" => explore(),
            _ => {
                let mut targets = bosses();
                if targets.is_empty() {
                    targets = quest_tiles();
                }
                if targets.is_empty() {
                    explore()
                } else {
                    Self::Targets(targets)
                }
            }
        }
    }

    fn feasible(&self, tree: &Tree) -> bool {
        match self {
            Self::Targets(targets) => targets.iter().all(|&i| tree.reaches(i)),
            Self::Explore { candidates, needed } => {
                candidates.iter().filter(|&&i| tree.reaches(i)).count() >= *needed
            }
        }
    }

    // All obstacles are passable here. Even a zero-hazard quest has one minimum hazard set.
    fn min_hazard_sets(
        &self,
        adj: &[Vec<usize>],
        start: usize,
        hazards: &[usize],
    ) -> Vec<MinHazardSet> {
        let mut allowed = vec![true; adj.len()];
        let mut best = MinSet::default();
        subsets(hazards, &mut allowed, 0, &mut |mask, count| {
            let tree = Tree::bfs(adj, start, mask);
            if self.feasible(&tree) {
                best.push_with(count, || MinHazardSet {
                    allowed: mask.to_vec(),
                    hazards: hazards.iter().copied().filter(|&i| mask[i]).collect(),
                    tree,
                });
            }
        });
        best.into_values()
    }
}

pub(super) struct MinHazardSet {
    pub allowed: Vec<bool>,
    pub hazards: Vec<usize>,
    pub tree: Tree,
}

pub(super) struct Problem {
    pub nodes: Vec<Node>,
    pub adj: Vec<Vec<usize>>,
    pub start: usize,
    goal: Goal,
    pub hazards: Vec<usize>,
    pub obstacles: Vec<usize>,
    pub min_hazard_sets: Vec<MinHazardSet>,
    pub inventory: Inventory,
}

impl Problem {
    pub(super) fn from_snapshot(snap: &ExpeditionSnapshot) -> Option<Self> {
        let graph = snap.map.tile_graph();
        let start = graph.party_node(snap)?;
        let tiles: Vec<_> = graph
            .tiles
            .into_iter()
            .map(|(area, tile)| {
                let curio = tile.curio.as_ref();
                TileSpec {
                    area_id: &area.id,
                    tile_index: tile.index,
                    is_room: area.kind == AreaKind::Room,
                    is_secret: area.is_secret,
                    knowledge: tile.knowledge,
                    content: tile.content,
                    is_boss: tile.is_boss_battle(),
                    curio_id: curio.and_then(|c| c.id.as_deref()),
                    curio_is_quest: curio.is_some_and(|c| c.is_quest),
                    curio_quest_supply: curio.and_then(|c| c.quest_supply.as_deref()),
                    encounter_monster_ids: tile
                        .encounter
                        .as_ref()
                        .map_or(&[][..], |e| &e.monster_ids),
                }
            })
            .collect();
        let stock = snap
            .supplies
            .iter()
            .map(|(id, s)| (id.as_str(), s.amount))
            .collect();
        let court = crimson_court(
            &snap.dungeon_id,
            snap.supply_count("the_blood"),
            tiles.iter().filter_map(|t| t.curio_id),
        );
        let loot = LootTable::new(&snap.dungeon_id, snap.difficulty, court);
        Self::compile(
            &tiles,
            graph.adj,
            start,
            &snap.quest_type,
            &snap.goal_ids,
            stock,
            &loot,
        )
    }

    pub(super) fn compile(
        tiles: &[TileSpec],
        adj: Vec<Vec<usize>>,
        start: usize,
        quest_type: &str,
        goal_ids: &[String],
        stock: BTreeMap<&str, i32>,
        loot: &LootTable,
    ) -> Option<Self> {
        tiles.get(start)?;
        let goal = Goal::recognize(tiles, start, quest_type, goal_ids);
        let mut hazards = Vec::new();
        let mut obstacles = Vec::new();
        for (i, tile) in tiles.iter().enumerate() {
            if i == start {
                continue;
            }
            if tile.content.has_battle()
                || (tile.content == TileContent::Trap && !tile.knowledge.is_revealed())
            {
                hazards.push(i);
            } else if tile.content == TileContent::Obstacle {
                obstacles.push(i);
            }
        }
        let min_hazard_sets = goal.min_hazard_sets(&adj, start, &hazards);
        if min_hazard_sets.is_empty() {
            return None;
        }
        let inventory = Inventory::new(tiles, &goal, stock, loot);
        let nodes = tiles
            .iter()
            .map(|t| Node {
                tile: TileRef {
                    area_id: t.area_id.to_owned(),
                    tile_index: t.tile_index,
                },
                is_room: t.is_room,
            })
            .collect();
        Some(Self {
            nodes,
            adj,
            start,
            goal,
            hazards,
            obstacles,
            min_hazard_sets,
            inventory,
        })
    }

    pub(super) fn bfs(&self, source: usize, allowed: &[bool]) -> Tree {
        Tree::bfs(&self.adj, source, allowed)
    }

    pub(super) fn feasible(&self, tree: &Tree) -> bool {
        self.goal.feasible(tree)
    }

    /// Visit every choice of objectives for a feasible allocation.
    pub(super) fn visit_objective_sets(&self, allowed: &[bool], mut visit: impl FnMut(&[usize])) {
        let tree = self.bfs(self.start, allowed);
        match &self.goal {
            Goal::Targets(targets) => visit(targets),
            Goal::Explore { candidates, needed } => {
                let rooms: Vec<_> = candidates
                    .iter()
                    .copied()
                    .filter(|&i| tree.reaches(i))
                    .collect();
                combinations(&rooms, *needed, &mut Vec::new(), &mut visit);
            }
        }
    }

    /// Emit actions on first arrival, with the objective before any loot at that tile.
    pub(super) fn route(
        &self,
        nodes: &[usize],
        objectives: &[usize],
        picks: &[CurioPick],
    ) -> RoutePlan {
        let mut seen = vec![false; self.nodes.len()];
        let mut actions = Vec::new();
        let mut path = Vec::with_capacity(nodes.len());
        for &i in nodes {
            let tile = &self.nodes[i].tile;
            path.push(tile.clone());
            if !seen[i] {
                seen[i] = true;
                if objectives.contains(&i) {
                    actions.push(TileAction::Objective { tile: tile.clone() });
                }
                if let Some(pick) = picks.iter().find(|p| p.node == i) {
                    actions.push(TileAction::Curio {
                        tile: tile.clone(),
                        supply: pick.supply.map(str::to_owned),
                    });
                }
            }
        }
        RoutePlan { path, actions }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct CurioPick {
    pub node: usize,
    pub supply: Option<&'static str>,
}

pub(super) struct Curio {
    pub node: usize,
    pub options: Vec<(LootOption, Option<usize>)>,
}

pub(super) struct Inventory {
    pub amounts: Vec<usize>,
    pub shovel_slot: usize,
    pub curios: Vec<Curio>,
}

impl Inventory {
    fn new(
        tiles: &[TileSpec],
        goal: &Goal,
        mut stock: BTreeMap<&str, i32>,
        loot: &LootTable,
    ) -> Self {
        if let Goal::Targets(targets) = goal {
            for &i in targets {
                if let Some(id) = tiles[i].curio_quest_supply
                    && let Some(n) = stock.get_mut(id)
                {
                    *n = n.saturating_sub(1).max(0);
                }
            }
        }
        stock.entry("shovel").or_default();
        let slots: BTreeMap<_, _> = stock
            .keys()
            .copied()
            .enumerate()
            .map(|(i, k)| (k, i))
            .collect();
        let amounts = stock.values().map(|&n| n.max(0) as usize).collect();
        let mut curios = Vec::new();
        for (node, tile) in tiles.iter().enumerate() {
            let mut options = Vec::new();
            for &option in loot.tile_options(tile.content, tile.curio_id, tile.curio_is_quest) {
                let slot = match option.supply {
                    None => None,
                    Some(id) => match slots.get(id) {
                        Some(&index) => Some(index),
                        None => continue,
                    },
                };
                options.push((option, slot));
            }
            if !options.is_empty() {
                curios.push(Curio { node, options });
            }
        }
        Self {
            amounts,
            shovel_slot: slots["shovel"],
            curios,
        }
    }
}
