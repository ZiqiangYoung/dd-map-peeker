mod monster;

use std::collections::HashMap;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};

/// Read-only resolver for original Darkest Dungeon game assets with built-in
/// atmospheric SVG fallbacks when the local game install is unavailable.
#[derive(Debug, Clone)]
pub struct AssetResolver {
    game_dir: Option<PathBuf>,
    monster_cache: Arc<RwLock<HashMap<String, ResolvedAsset>>>,
}

/// Resolved HTTP-ready binary asset payload.
#[derive(Debug, Clone)]
pub struct ResolvedAsset {
    pub bytes: Vec<u8>,
    pub content_type: &'static str,
    pub is_original: bool,
}

impl AssetResolver {
    pub fn discover(explicit: Option<&Path>) -> Self {
        let game_dir = discover_game_dir(explicit);
        Self {
            game_dir,
            monster_cache: Default::default(),
        }
    }

    pub fn game_dir(&self) -> Option<&Path> {
        self.game_dir.as_deref()
    }

    pub fn has_original_assets(&self) -> bool {
        self.game_dir.is_some()
    }

    /// Resolve a map sprite (`panels/icons_map/*.png` or Crimson Court boss icon).
    pub fn map_icon(&self, name: &str) -> Option<ResolvedAsset> {
        let rel_candidates: &[&str] = match name {
            "hall_clear" => &["panels/icons_map/hall_clear.png"],
            "hall_dark" => &["panels/icons_map/hall_dark.png"],
            "hall_dim" => &["panels/icons_map/hall_dim.png"],
            "hall_door" => &["panels/icons_map/hall_door.png"],
            "indicator" => &["panels/icons_map/indicator.png"],
            "marker_battle" => &["panels/icons_map/marker_battle.png"],
            "marker_curio" => &["panels/icons_map/marker_curio.png"],
            "marker_hunger" => &["panels/icons_map/marker_hunger.png"],
            "marker_obstacle" => &["panels/icons_map/marker_obstacle.png"],
            "marker_room_visited" => &["panels/icons_map/marker_room_visited.png"],
            "marker_secret" => &["panels/icons_map/marker_secret.png"],
            "marker_trap" => &["panels/icons_map/marker_trap.png"],
            "moving_room" => &["panels/icons_map/moving_room.png"],
            "room_battle" => &["panels/icons_map/room_battle.png"],
            "room_boss" => &["panels/icons_map/room_boss.png"],
            "room_curio" => &["panels/icons_map/room_curio.png"],
            "room_empty" => &["panels/icons_map/room_empty.png"],
            "room_entrance" => &["panels/icons_map/room_entrance.png"],
            "room_treasure" => &["panels/icons_map/room_treasure.png"],
            "room_unknown" => &["panels/icons_map/room_unknown.png"],
            "scoutingbanner" => &["panels/icons_map/scoutingbanner.png"],
            "cc_boss" => &[
                "dlc/580100_crimson_court/features/crimson_court/panels/icons_map/CC_BossIcon.png",
                "panels/icons_map/room_boss.png",
            ],
            _ => return None,
        };

        if let Some(asset) = self.read_first_png(rel_candidates) {
            return Some(asset);
        }

        Some(ResolvedAsset {
            bytes: fallback_map_svg(name).into_bytes(),
            content_type: "image/svg+xml; charset=utf-8",
            is_original: false,
        })
    }

    /// Resolve a whitelisted UI chrome texture (`panels/panel_map.png`, `panels/panel_banner.png`, etc.).
    pub fn ui_asset(&self, name: &str) -> Option<ResolvedAsset> {
        let rel_candidates: &[&str] = match name {
            "panel_map" => &["panels/panel_map.png"],
            "panel_banner" => &["panels/panel_banner.png"],
            "side_decor" => &["panels/side_decor.png"],
            "quest_complete" => &["overlays/quest_complete.png"],
            "seal_affliction" => &["panels/seal.affliction.png"],
            "seal_heroic" => &["panels/seal.heroic.png"],
            _ => return None,
        };

        self.read_first_png(rel_candidates)
    }

    /// Resolve a supply or provision icon (`inv_supply+<id>.png`, `inv_provision+_2.png`, DLC).
    pub fn supply_icon(&self, id: &str) -> Option<ResolvedAsset> {
        if !is_safe_ident(id) {
            return None;
        }

        let candidates: Vec<String> = match id {
            "food" => vec![
                "panels/icons_equip/provision/inv_provision+_2.png".into(),
                "panels/icons_equip/provision/inv_provision+_0.png".into(),
            ],
            "the_blood" => vec![
                "dlc/580100_crimson_court/features/crimson_court/panels/icons_equip/estate/inv_estate+the_blood.png".into(),
                "panels/icons_equip/supply/inv_supply+the_blood.png".into(),
            ],
            "the_cure" => vec![
                "dlc/580100_crimson_court/features/crimson_court/panels/icons_equip/estate/inv_estate+the_cure.png".into(),
                "panels/icons_equip/supply/inv_supply+the_cure.png".into(),
            ],
            "snake_scale" | "aegis_scale" => vec![
                "dlc/702540_shieldbreaker/panels/icons_equip/estate/inv_estate+snake_scale.png".into(),
                "dlc/702540_shieldbreaker/panels/icons_equip/supply/inv_supply+snake_scale.png".into(),
            ],
            "spice" => vec![
                "dlc/735730_color_of_madness/panels/icons_equip/supply/inv_supply+spice.png".into(),
                "panels/icons_equip/supply/inv_supply+spice.png".into(),
            ],
            other => vec![
                format!("panels/icons_equip/supply/inv_supply+{other}.png"),
                format!("dlc/735730_color_of_madness/panels/icons_equip/supply/inv_supply+{other}.png"),
                format!("dlc/580100_crimson_court/features/crimson_court/panels/icons_equip/supply/inv_supply+{other}.png"),
                format!("dlc/702540_shieldbreaker/panels/icons_equip/supply/inv_supply+{other}.png"),
            ],
        };

        let refs: Vec<&str> = candidates.iter().map(String::as_str).collect();
        if let Some(asset) = self.read_first_png(&refs) {
            return Some(asset);
        }

        Some(ResolvedAsset {
            bytes: fallback_supply_svg(id).into_bytes(),
            content_type: "image/svg+xml; charset=utf-8",
            is_original: false,
        })
    }

    /// Resolve a loot icon (gold, heirloom, gem, quest_item).
    pub fn loot_icon(&self, item_type: &str, id: &str) -> Option<ResolvedAsset> {
        if !is_safe_ident(item_type) || (!id.is_empty() && !is_safe_ident(id)) {
            return None;
        }

        let candidates: Vec<String> = match item_type {
            "gold" => vec![
                "panels/icons_equip/gold/inv_gold+_2.png".into(),
                "panels/icons_equip/gold/inv_gold+_0.png".into(),
            ],
            "heirloom" => vec![
                format!("panels/icons_equip/heirloom/inv_heirloom+{id}.png"),
                format!("dlc/580100_crimson_court/features/districts/panels/icons_equip/heirloom/inv_heirloom+{id}.png"),
                format!("dlc/735730_color_of_madness/panels/icons_equip/heirloom/inv_heirloom+{id}.png"),
            ],
            "gem" => vec![format!("panels/icons_equip/gem/inv_gem+{id}.png")],
            "quest_item" => vec![
                format!("panels/icons_equip/quest_item/inv_quest_item+{id}.png"),
                format!("dlc/580100_crimson_court/features/crimson_court/panels/icons_equip/quest_item/inv_quest_item+{id}.png"),
            ],
            "estate" => vec![
                format!("dlc/580100_crimson_court/features/crimson_court/panels/icons_equip/estate/inv_estate+{id}.png"),
                format!("dlc/702540_shieldbreaker/panels/icons_equip/estate/inv_estate+{id}.png"),
                format!("dlc/735730_color_of_madness/panels/icons_equip/estate/inv_estate+{id}.png"),
            ],
            "shard" => vec![
                "dlc/735730_color_of_madness/panels/icons_equip/shard/inv_shard+_0.png".into(),
                "dlc/735730_color_of_madness/panels/icons_equip/shard/inv_shard+.png".into(),
            ],
            "trinket" => vec![
                format!("panels/icons_equip/trinket/inv_trinket+{id}.png"),
                format!("dlc/580100_crimson_court/features/crimson_court/panels/icons_equip/trinket/inv_trinket+{id}.png"),
                format!("dlc/702540_shieldbreaker/panels/icons_equip/trinket/inv_trinket+{id}.png"),
                format!("dlc/735730_color_of_madness/panels/icons_equip/trinket/inv_trinket+{id}.png"),
            ],
            _ => return None,
        };

        let refs: Vec<&str> = candidates.iter().map(String::as_str).collect();
        if let Some(asset) = self.read_first_png(&refs) {
            return Some(asset);
        }

        Some(ResolvedAsset {
            bytes: fallback_supply_svg(if id.is_empty() { item_type } else { id }).into_bytes(),
            content_type: "image/svg+xml; charset=utf-8",
            is_original: false,
        })
    }

    /// Resolve a hero roster portrait (`85×85`), supporting vanilla + DLC classes and colour skins A–D.
    pub fn hero_portrait(&self, class_id: &str, variant: u8) -> Option<ResolvedAsset> {
        if !is_safe_ident(class_id) {
            return None;
        }
        let letter = match variant {
            0 => 'A',
            1 => 'B',
            2 => 'C',
            _ => 'D',
        };

        let mut candidates = Vec::with_capacity(12);
        for v in [letter, 'A'] {
            candidates.push(format!(
                "heroes/{class_id}/{class_id}_{v}/{class_id}_portrait_roster.png"
            ));
            candidates.push(format!(
                "dlc/580100_crimson_court/features/{class_id}/heroes/{class_id}/{class_id}_{v}/{class_id}_portrait_roster.png"
            ));
            candidates.push(format!(
                "dlc/702540_shieldbreaker/heroes/{class_id}/{class_id}_{v}/{class_id}_portrait_roster.png"
            ));
            candidates.push(format!(
                "dlc/445700_musketeer/heroes/{class_id}/{class_id}_{v}/{class_id}_portrait_roster.png"
            ));
            candidates.push(format!(
                "dlc/1117860_arena_mp/heroes/{class_id}/{class_id}_{v}/{class_id}_portrait_roster.png"
            ));
            candidates.push(format!(
                "dlc/4964110_fires_edge/features/{class_id}/heroes/{class_id}/{class_id}_{v}/{class_id}_portrait_roster.png"
            ));
        }

        let refs: Vec<&str> = candidates.iter().map(String::as_str).collect();
        if let Some(asset) = self.read_first_png(&refs) {
            return Some(asset);
        }

        Some(ResolvedAsset {
            bytes: fallback_hero_svg(class_id).into_bytes(),
            content_type: "image/svg+xml; charset=utf-8",
            is_original: false,
        })
    }

    /// Resolve a dungeon atmosphere loading-screen artwork.
    pub fn dungeon_background(&self, dungeon_id: &str) -> Option<ResolvedAsset> {
        let rel_candidates: &[&str] = match dungeon_id {
            "crypts" => &["loading_screen/loading_screen.crypts_0.png"],
            "weald" => &["loading_screen/loading_screen.weald_0.png"],
            "warrens" => &["loading_screen/loading_screen.warrens_0.png"],
            "cove" => &["loading_screen/loading_screen.cove_0.png"],
            "darkestdungeon" => &["loading_screen/loading_screen.darkestdungeon_0.png"],
            "courtyard" => &[
                "dlc/580100_crimson_court/features/crimson_court/loading_screen/loading_screen.courtyard_0.png",
                "loading_screen/loading_screen.crypts_0.png",
            ],
            "farm" | "farmstead" => &[
                "dlc/735730_color_of_madness/loading_screen/loading_screen.farm_0.png",
                "loading_screen/loading_screen.weald_0.png",
            ],
            "town" => &["loading_screen/loading_screen.town_0.png"],
            _ => &["loading_screen/loading_screen.town_0.png"],
        };

        if let Some(asset) = self.read_first_png(rel_candidates) {
            return Some(asset);
        }

        Some(ResolvedAsset {
            bytes: fallback_dungeon_bg_svg(dungeon_id).into_bytes(),
            content_type: "image/svg+xml; charset=utf-8",
            is_original: false,
        })
    }

    fn read_first_png(&self, rel_paths: &[&str]) -> Option<ResolvedAsset> {
        let root = self.game_dir.as_deref()?;
        for rel in rel_paths {
            let full = root.join(rel);
            if full.is_file()
                && let Ok(bytes) = fs::read(&full)
            {
                return Some(ResolvedAsset {
                    bytes,
                    content_type: "image/png",
                    is_original: true,
                });
            }
        }
        None
    }
}

fn is_safe_ident(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 64
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

fn is_valid_game_dir(dir: &Path) -> bool {
    dir.join("panels/icons_map/room_empty.png").is_file()
}

/// Auto-discover Darkest Dungeon installation directory across Steam, Flatpak,
/// Steam Deck SD cards, macOS, Windows, and Steam `libraryfolders.vdf`.
pub fn discover_game_dir(explicit: Option<&Path>) -> Option<PathBuf> {
    if let Some(exp) = explicit {
        let resolved = expand_tilde(exp);
        if is_valid_game_dir(&resolved) {
            return Some(fs::canonicalize(&resolved).unwrap_or(resolved));
        }
    }

    if let Ok(env_dir) = env::var("DD_GAME_DIR") {
        let p = expand_tilde(Path::new(&env_dir));
        if is_valid_game_dir(&p) {
            return Some(fs::canonicalize(&p).unwrap_or(p));
        }
    }

    let mut steam_roots = Vec::new();
    if let Some(home) = env::var_os("HOME").map(PathBuf::from) {
        steam_roots.push(home.join(".local/share/Steam"));
        steam_roots.push(home.join(".steam/steam"));
        steam_roots.push(home.join(".var/app/com.valvesoftware.Steam/.local/share/Steam"));
        steam_roots.push(home.join("Library/Application Support/Steam"));
    }

    let mut candidates = Vec::new();
    for root in &steam_roots {
        candidates.push(root.join("steamapps/common/DarkestDungeon"));
        // Parse Steam libraryfolders.vdf for secondary drives / Steam Deck microSD cards
        let vdf = root.join("steamapps/libraryfolders.vdf");
        if let Ok(text) = fs::read_to_string(&vdf) {
            for lib in parse_vdf_library_paths(&text) {
                candidates.push(lib.join("steamapps/common/DarkestDungeon"));
            }
        }
    }

    // Steam Deck removable SD card common mount points
    if let Ok(entries) = fs::read_dir("/run/media") {
        for entry in entries.flatten() {
            let p = entry.path();
            candidates.push(p.join("steamapps/common/DarkestDungeon"));
            if let Ok(sub) = fs::read_dir(&p) {
                for s in sub.flatten() {
                    candidates.push(s.path().join("steamapps/common/DarkestDungeon"));
                }
            }
        }
    }

    for cand in candidates {
        if is_valid_game_dir(&cand) {
            return Some(fs::canonicalize(&cand).unwrap_or(cand));
        }
    }

    None
}

fn parse_vdf_library_paths(vdf: &str) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for line in vdf.lines() {
        let trimmed = line.trim();
        if !trimmed.starts_with("\"path\"") {
            continue;
        }
        let parts: Vec<&str> = trimmed.split('"').collect();
        if parts.len() >= 4 {
            let raw = parts[3].replace("\\\\", "\\");
            if !raw.is_empty() {
                out.push(PathBuf::from(raw));
            }
        }
    }
    out
}

fn expand_tilde(path: &Path) -> PathBuf {
    let Some(s) = path.to_str() else {
        return path.to_path_buf();
    };
    if let Some(rest) = s.strip_prefix("~/")
        && let Some(home) = env::var_os("HOME")
    {
        return PathBuf::from(home).join(rest);
    }
    path.to_path_buf()
}

/// Hand-crafted Darkest Dungeon style SVG fallbacks matching exact original sprite geometry.
fn fallback_map_svg(name: &str) -> String {
    match name {
        "hall_clear" => r##"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24"><rect x="1" y="1" width="22" height="22" fill="#706d64" stroke="#080808" stroke-width="2"/><rect x="3" y="3" width="18" height="18" fill="none" stroke="#969285" stroke-opacity="0.4"/></svg>"##.into(),
        "hall_dim" => r##"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24"><rect x="1" y="1" width="22" height="22" fill="#2e2d2a" stroke="#060606" stroke-width="2"/><rect x="4" y="4" width="16" height="16" fill="#201f1d" stroke="#4d4b44" stroke-width="1"/></svg>"##.into(),
        "hall_dark" => r##"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24"><rect x="1" y="1" width="22" height="22" fill="#181716" stroke="#050505" stroke-width="2"/></svg>"##.into(),
        "hall_door" => r##"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24"><rect x="1" y="1" width="22" height="22" fill="#2b2626" stroke="#9e1100" stroke-width="2"/><path d="M7 22V6a5 5 0 0 1 10 0v16M4 13h16M4 18h16" stroke="#c81800" stroke-width="1.8" fill="none"/></svg>"##.into(),
        "marker_battle" => r##"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24"><rect x="1" y="1" width="22" height="22" rx="2" fill="#9a0c00" stroke="#080808" stroke-width="1.5"/><path d="M5 5l14 14M19 5L5 19" stroke="#0a0505" stroke-width="3.2" stroke-linecap="round"/><path d="M6 15l3 3M18 15l-3 3" stroke="#ff3824" stroke-width="1.4"/></svg>"##.into(),
        "marker_curio" => r##"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24"><rect x="1" y="1" width="22" height="22" rx="2" fill="#156e6a" stroke="#080808" stroke-width="1.5"/><path d="M12 4l6 6-3 9H9L6 10z" fill="#071212" stroke="#4ff0e2" stroke-width="1.5"/></svg>"##.into(),
        "marker_trap" => r##"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24"><rect x="1" y="1" width="22" height="22" rx="2" fill="#5e2a8c" stroke="#080808" stroke-width="1.5"/><path d="M4 17l3-10 3 6 2-8 2 8 3-6 3 10z" fill="#0d0614" stroke="#d59cff" stroke-width="1.3"/></svg>"##.into(),
        "marker_obstacle" => r##"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24"><rect x="1" y="1" width="22" height="22" rx="2" fill="#164b7a" stroke="#080808" stroke-width="1.5"/><rect x="5" y="5" width="14" height="14" fill="#060d16" stroke="#66beff" stroke-width="1.8"/></svg>"##.into(),
        "marker_hunger" => r##"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24"><rect x="1" y="1" width="22" height="22" rx="2" fill="#4f661d" stroke="#080808" stroke-width="1.5"/><path d="M16 5c3 0 4 4 1 7l-4 4-4 3-2-2 3-4 4-4c1-2 1-4 2-4z" fill="#0d1205" stroke="#c7e655" stroke-width="1.5"/></svg>"##.into(),
        "marker_secret" => r##"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24"><rect x="1" y="1" width="22" height="22" rx="2" fill="#7a4c09" stroke="#f5c242" stroke-width="1.8"/><polygon points="12,3 14.7,9 21,9.5 16.2,13.8 17.6,20 12,16.7 6.4,20 7.8,13.8 3,9.5 9.3,9" fill="#090704" stroke="#ffe073" stroke-width="1.4"/></svg>"##.into(),
        "indicator" => r##"<svg xmlns="http://www.w3.org/2000/svg" width="51" height="48" viewBox="0 0 51 48"><defs><radialGradient id="g"><stop offset="0%" stop-color="#ffef6b"/><stop offset="55%" stop-color="#ff6d00" stop-opacity="0.85"/><stop offset="100%" stop-color="#000" stop-opacity="0"/></radialGradient></defs><circle cx="25.5" cy="24" r="22" fill="url(#g)"/><path d="M25.5 4c3 8 8 11 6 19-2 5-10 5-12 0-2-6 3-11 6-19z" fill="#ffe14a"/><path d="M19 20h13l-2 9h-2v13h-5V29h-2z" fill="#0a0807" stroke="#ffb347" stroke-width="1.2"/></svg>"##.into(),
        "marker_room_visited" => r##"<svg xmlns="http://www.w3.org/2000/svg" width="64" height="64" viewBox="0 0 64 64"><rect x="2" y="2" width="60" height="60" fill="none" stroke="#c8ad55" stroke-width="4"/><rect x="6" y="6" width="52" height="52" fill="none" stroke="#080808" stroke-width="2"/><path d="M20 33l8 8 16-17" fill="none" stroke="#080808" stroke-width="8" stroke-linecap="round" stroke-linejoin="round"/><path d="M20 33l8 8 16-17" fill="none" stroke="#d8be6a" stroke-width="4" stroke-linecap="round" stroke-linejoin="round"/></svg>"##.into(),
        "room_entrance" => room_svg("#47632d", "#74a644", r##"<path d="M20 50V26a12 12 0 0 1 24 0v24z" fill="#2c3d1c" stroke="#070707" stroke-width="3"/>"##),
        "room_battle" => room_svg("#9c1306", "#ff3b19", r##"<circle cx="32" cy="27" r="9" fill="#080404"/><path d="M18 49c2-10 9-14 14-14s12 4 14 14z" fill="#080404"/><circle cx="29" cy="27" r="2" fill="#ff3b19"/><circle cx="35" cy="27" r="2" fill="#ff3b19"/>"##),
        "room_boss" | "cc_boss" => room_svg("#a81a00", "#ff6817", r##"<path d="M20 26a12 12 0 0 1 24 0c0 7-3 10-4 17H24c-1-7-4-10-4-17z" fill="#ff4d1a" stroke="#080404" stroke-width="2.5"/><circle cx="27" cy="28" r="3" fill="#080404"/><circle cx="37" cy="28" r="3" fill="#080404"/><path d="M26 39h12" stroke="#080404" stroke-width="3"/>"##),
        "room_curio" => room_svg("#225e5c", "#5ad1c6", r##"<path d="M20 20h24l-5 15h-14zM27 35h10v8H27zM22 43h20v5H22z" fill="#071212" stroke="#75f0e4" stroke-width="1.5"/>"##),
        "room_treasure" => room_svg("#7c5711", "#f0c14b", r##"<rect x="16" y="24" width="32" height="22" rx="2" fill="#f0c14b" stroke="#080705" stroke-width="3"/><path d="M16 32h32M29 30h6v6h-6z" stroke="#080705" stroke-width="2.5" fill="#7c5711"/>"##),
        "room_empty" => room_svg("#363940", "#5d626e", r##"<path d="M14 44h36M18 38h28M22 44v6M32 38v12M42 44v6" stroke="#0b0c0e" stroke-width="2.2"/>"##),
        _ => room_svg("#1a1a1a", "#3a3a3a", ""),
    }
}

fn room_svg(bg: &str, glow: &str, inner: &str) -> String {
    format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="64" height="64" viewBox="0 0 64 64"><defs><radialGradient id="rg"><stop offset="0%" stop-color="{glow}"/><stop offset="100%" stop-color="{bg}"/></radialGradient></defs><rect x="0" y="0" width="64" height="64" fill="#4f4f4d"/><rect x="3" y="3" width="58" height="58" fill="#080808"/><rect x="7" y="7" width="50" height="50" fill="url(#rg)" stroke="#6c6b66" stroke-width="2"/>{inner}</svg>"##
    )
}

fn fallback_supply_svg(id: &str) -> String {
    let (accent, glyph) = match id {
        "shovel" => ("#89a7c2", "⛏"),
        "skeleton_key" => ("#e5c158", "⚷"),
        "holy_water" => ("#6cd9e0", "✦"),
        "medicinal_herbs" => ("#7ec850", "❀"),
        "bandage" => ("#e3ded3", "✚"),
        "antivenom" => ("#98d640", "⚗"),
        "torch" => ("#ff8826", "♨"),
        "food" => ("#c99c58", "◈"),
        "firewood" => ("#c97b42", "△"),
        "dog_treats" => ("#d95f4a", "★"),
        "gold" => ("#f0c14b", "◉"),
        _ => ("#c8b46e", "◆"),
    };
    format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="72" height="144" viewBox="0 0 72 144"><rect x="2" y="2" width="68" height="140" fill="#0d0c0b" stroke="#47443d" stroke-width="3"/><rect x="7" y="7" width="58" height="130" fill="#161412" stroke="#292622" stroke-width="1.5"/><text x="36" y="84" text-anchor="middle" font-size="34" fill="{accent}">{glyph}</text></svg>"##
    )
}

fn fallback_hero_svg(class_id: &str) -> String {
    let initial = class_id
        .chars()
        .next()
        .map(|c| c.to_ascii_uppercase())
        .unwrap_or('H');
    format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="85" height="85" viewBox="0 0 85 85"><rect width="85" height="85" fill="#11100f"/><rect x="3" y="3" width="79" height="79" fill="#1b1916" stroke="#635c4e" stroke-width="3"/><text x="42.5" y="55" text-anchor="middle" font-family="serif" font-size="36" font-weight="bold" fill="#c8b46e">{initial}</text></svg>"##
    )
}

fn fallback_dungeon_bg_svg(dungeon_id: &str) -> String {
    let (top, mid, glow) = match dungeon_id {
        "crypts" => ("#141923", "#0b0d12", "#3e4b63"),
        "weald" => ("#111f18", "#090e0b", "#355c42"),
        "warrens" => ("#221512", "#100a08", "#61382c"),
        "cove" => ("#0f2026", "#070e12", "#2b6370"),
        "darkestdungeon" => ("#261012", "#0e0607", "#732328"),
        "courtyard" => ("#241114", "#0c0607", "#6b252e"),
        "farm" | "farmstead" => ("#112221", "#080f10", "#326e67"),
        _ => ("#1b1814", "#0a0908", "#574a35"),
    };
    format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="720" height="1600" viewBox="0 0 720 1600" preserveAspectRatio="xMidYMid slice"><defs><radialGradient id="g1" cx="50%" cy="22%" r="65%"><stop offset="0%" stop-color="{glow}" stop-opacity="0.42"/><stop offset="60%" stop-color="{top}" stop-opacity="0.22"/><stop offset="100%" stop-color="{mid}" stop-opacity="0.96"/></radialGradient><radialGradient id="g2" cx="50%" cy="82%" r="58%"><stop offset="0%" stop-color="{glow}" stop-opacity="0.28"/><stop offset="100%" stop-color="#050506" stop-opacity="0.95"/></radialGradient></defs><rect width="720" height="1600" fill="{mid}"/><rect width="720" height="1600" fill="url(#g1)"/><rect width="720" height="1600" fill="url(#g2)"/><g stroke="{glow}" stroke-opacity="0.16" fill="none" stroke-width="2"><path d="M90 1560V420C90 210 220 90 360 90s270 120 270 330v1140"/><path d="M150 1560V450c0-165 95-260 210-260s210 95 210 260v1110"/><line x1="360" y1="90" x2="360" y2="290"/><circle cx="360" cy="240" r="54"/></g></svg>"##
    )
}
