use std::collections::BTreeSet;

use serde::Serialize;

use crate::game::model::{DungeonMap, ExpeditionSnapshot};

/// A single tile coordinate along a computed point-to-point shortest route.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct RouteTileStep {
    pub area_id: String,
    pub tile_index: usize,
    pub mx: f32,
    pub my: f32,
    pub gx: i32,
    pub gy: i32,
}

/// Computed tactical shortest path from the party's current position to a target area/tile.
#[derive(Debug, Clone, Serialize)]
pub struct RoutePlan {
    pub from_area: String,
    pub to_area: String,
    /// Ordered list of area IDs traversed (inclusive of start and end).
    pub areas: Vec<String>,
    /// Ordered tile-by-tile path from start tile to destination tile.
    pub tiles: Vec<RouteTileStep>,
    /// Set of grid coordinates `(gx, gy)` highlighted on the map canvas.
    pub highlighted_coords: BTreeSet<(i32, i32)>,
    pub rooms_crossed: usize,
    pub corridor_tiles: usize,
    pub battles: usize,
    pub obstacles: usize,
    pub traps: usize,
    pub hunger_checks: usize,
    #[serde(default)]
    pub buffered_hunger_passes: usize,
    pub curios: usize,
}

/// Point-to-point routing is temporarily disabled.
pub fn compute_route(_map: &DungeonMap, _from_area: &str, _to_area: &str) -> Option<RoutePlan> {
    None
}

/// Routing from the party's saved position is temporarily disabled.
pub fn compute_route_for_snapshot(
    _snap: &ExpeditionSnapshot,
    _to_area: &str,
    _to_tile_index: Option<usize>,
) -> Option<RoutePlan> {
    None
}

/// Routing between individual tiles is temporarily disabled.
pub fn compute_route_from_tile(
    _map: &DungeonMap,
    _from_area: &str,
    _from_tile_index: Option<usize>,
    _to_area: &str,
    _to_tile_index: Option<usize>,
) -> Option<RoutePlan> {
    None
}
