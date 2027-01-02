pub mod assets;
pub mod curios;
pub mod encounters;
pub mod heroes;
pub mod install;
pub mod locale;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde::Serialize;

use self::assets::AssetStore;
use self::encounters::EncounterDb;
use self::install::discover_game_dir;
use self::locale::Locale;

/// Summary of local game installation capabilities exposed to clients.
#[derive(Debug, Clone, Serialize)]
pub struct Capabilities {
    pub original_assets: bool,
    pub official_locale: bool,
    pub encounter_tables: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub game_dir: Option<String>,
}

/// Unified immutable game knowledge base & read-only local asset store.
/// Eliminates telescoping `_with_loc_and_mash` parameters across the entire codebase.
#[derive(Debug, Clone)]
pub struct GameData {
    game_dir: Option<PathBuf>,
    pub locale: Locale,
    pub encounters: EncounterDb,
    pub assets: AssetStore,
}

impl GameData {
    /// Auto-discover local Darkest Dungeon installation (or honor `explicit_game_dir`)
    /// and load official localization, encounter mash tables, monster sizes, and asset store.
    pub fn discover(explicit_game_dir: Option<&Path>) -> Arc<Self> {
        Self::from_game_dir(discover_game_dir(explicit_game_dir))
    }

    pub fn from_game_dir(game_dir: Option<PathBuf>) -> Arc<Self> {
        let dir_ref = game_dir.as_deref();
        let locale = Locale::from_game_dir(dir_ref);
        let encounters = EncounterDb::from_game_dir(dir_ref);
        let assets = AssetStore::new(game_dir.clone());
        Arc::new(Self {
            game_dir,
            locale,
            encounters,
            assets,
        })
    }

    /// Zero-filesystem instance using built-in Chinese fallbacks and SVG sprites.
    pub fn offline() -> Arc<Self> {
        Self::from_game_dir(None)
    }

    pub fn with_components(locale: Locale, encounters: EncounterDb, assets: AssetStore) -> Arc<Self> {
        let game_dir = assets.game_dir().map(Path::to_path_buf);
        Arc::new(Self {
            game_dir,
            locale,
            encounters,
            assets,
        })
    }

    pub fn game_dir(&self) -> Option<&Path> {
        self.game_dir.as_deref()
    }

    pub fn capabilities(&self) -> Capabilities {
        Capabilities {
            original_assets: self.assets.has_original_assets(),
            official_locale: self.locale.has_official_strings(),
            encounter_tables: self.encounters.is_loaded(),
            game_dir: self
                .game_dir
                .as_ref()
                .map(|p| p.to_string_lossy().into_owned()),
        }
    }
}

/// Strip tier suffixes `_A`..=`_E` from a Darkest Dungeon monster identifier.
pub fn strip_tier_suffix(id: &str) -> &str {
    for suffix in ["_A", "_B", "_C", "_D", "_E"] {
        if let Some(base) = id.strip_suffix(suffix) {
            return base;
        }
    }
    id
}

/// Normalize regional dungeon aliases (`farmstead` -> `farm`, `crypt` -> `crypts`).
pub fn canonical_dungeon_id(id: &str) -> &str {
    match id {
        "farmstead" => "farm",
        "crypt" => "crypts",
        other => other,
    }
}

/// Map a raw mash monster ID (including tier and legacy Warrens aliases) to its base sprite folder.
pub fn canonical_monster_sprite_id(raw_id: &str) -> String {
    match strip_tier_suffix(raw_id) {
        "carrion_eater_large" => "carrion_eater_big",
        base => base,
    }
    .to_owned()
}
