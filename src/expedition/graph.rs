use std::collections::HashMap;

use super::{Area, AreaKind, DungeonMap, Expedition, Tile, TilePos};

/// Flattened undirected tile graph of a [`DungeonMap`] in canonical `(area, tile_idx)` order.
#[derive(Debug, Clone)]
pub struct TileGraph<'a> {
    pub tiles: Vec<(&'a Area, usize, &'a Tile)>,
    pub adj: Vec<Vec<usize>>,
    offsets: HashMap<&'a str, usize>,
}

impl DungeonMap {
    pub fn tile_graph(&self) -> TileGraph<'_> {
        let mut tiles = Vec::new();
        let mut offsets = HashMap::new();
        for area in self.areas.values().filter(|area| !area.tiles.is_empty()) {
            offsets.insert(area.id.as_str(), tiles.len());
            tiles.extend(
                area.tiles
                    .iter()
                    .enumerate()
                    .map(|(idx, tile)| (area, idx, tile)),
            );
        }

        let mut adj = vec![Vec::new(); tiles.len()];
        let mut connect = |a: usize, b: usize| {
            if a != b {
                adj[a].push(b);
                adj[b].push(a);
            }
        };
        for area in self.areas.values() {
            let Some(&first) = offsets.get(area.id.as_str()) else {
                continue;
            };
            if area.kind == AreaKind::Corridor {
                let last = first + area.tiles.len() - 1;
                for node in first..last {
                    connect(node, node + 1);
                }
                if let Some((a, b)) = &area.endpoints {
                    for (node, room) in [(first, a), (last, b)] {
                        if let Some(&other) = offsets.get(room.as_str()) {
                            connect(node, other);
                        }
                    }
                }
            }
            for (pos, tile) in area.tiles.iter().enumerate() {
                if let Some(&other) = tile.door_to.as_deref().and_then(|id| offsets.get(id)) {
                    connect(first + pos, other);
                }
            }
        }
        for neighbors in &mut adj {
            neighbors.sort_unstable();
            neighbors.dedup();
        }
        TileGraph {
            tiles,
            adj,
            offsets,
        }
    }
}

impl TileGraph<'_> {
    pub fn node_at(&self, pos: &TilePos) -> Option<usize> {
        let &first = self.offsets.get(pos.area.as_str())?;
        let (area, _, _) = self.tiles.get(first)?;
        (pos.tile < area.tiles.len()).then_some(first + pos.tile)
    }

    /// Resolve the party's current tile node, falling back to the entrance tile.
    pub fn party_node(&self, exp: &Expedition) -> Option<usize> {
        self.node_at(&exp.party_pos)
            .or_else(|| self.node_at(&TilePos::new(&exp.entrance, 0)))
    }
}
