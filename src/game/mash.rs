use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

use crate::game::localization::GameLocalization;
use crate::game::model::{AreaKind, EncounterInfo, EnemyGroup, TileContent};

/// Base game dungeons that ship `dungeons/<id>/<id>.<diff>.mash.darkest`.
const BASE_DUNGEONS: &[&str] = &[
    "crypts",
    "weald",
    "warrens",
    "cove",
    "darkestdungeon",
    "town",
];

/// Parsed encounter tables for a single `(dungeon, difficulty)` pair.
#[derive(Debug, Clone, Default)]
pub struct DungeonMashTable {
    pub hall: Vec<Vec<String>>,
    pub room: Vec<Vec<String>>,
    pub boss: Vec<Vec<String>>,
    pub stall: Vec<Vec<String>>,
    pub trap: Vec<Vec<String>>,
    pub named: HashMap<String, Vec<Vec<String>>>,
}

/// Strictly read-only catalog of Darkest Dungeon encounter tables (`*.mash.darkest`).
#[derive(Debug, Clone, Default)]
pub struct MashCatalog {
    loaded_files: Vec<PathBuf>,
    tables: HashMap<(String, i32), DungeonMashTable>,
    named_global: HashMap<String, Vec<Vec<String>>>,
}

impl MashCatalog {
    /// Load all base-game and official DLC encounter tables from `game_dir`.
    /// When `game_dir` is `None`, returns an empty catalog without touching the filesystem.
    pub fn from_game_dir(game_dir: Option<&Path>) -> Self {
        let mut catalog = Self::default();
        let Some(root) = game_dir else {
            return catalog;
        };

        // 1. Base dungeons (difficulty 1..=6) + DLC named-only supplements
        for &dungeon in BASE_DUNGEONS {
            for diff in 1..=6 {
                let base_path = root.join(format!("dungeons/{dungeon}/{dungeon}.{diff}.mash.darkest"));
                if base_path.is_file()
                    && let Ok(text) = fs::read_to_string(&base_path)
                {
                    catalog.load_table_str(dungeon, diff, &text);
                    catalog.loaded_files.push(base_path);
                }

                // DLC named-only mash supplements: merge ONLY `named:` entries so we never
                // shift 0-based `hall`/`room`/`boss` indices from the base dungeon table.
                let named_supplements = [
                    root.join(format!(
                        "dlc/580100_crimson_court/features/crimson_court/dungeons/{dungeon}/cc.{dungeon}.{diff}.mash.darkest"
                    )),
                    root.join(format!(
                        "dlc/702540_shieldbreaker/dungeons/{dungeon}/flashback.{dungeon}.{diff}.mash.darkest"
                    )),
                ];
                for sup in named_supplements {
                    if sup.is_file()
                        && let Ok(text) = fs::read_to_string(&sup)
                    {
                        catalog.merge_named_str(dungeon, diff, &text);
                        catalog.loaded_files.push(sup);
                    }
                }
            }
        }

        // 2. Crimson Court (`courtyard`) main & named mash tables
        for diff in 1..=6 {
            let main_path = root.join(format!(
                "dlc/580100_crimson_court/features/crimson_court/dungeons/courtyard/courtyard.{diff}.mash.darkest"
            ));
            if main_path.is_file()
                && let Ok(text) = fs::read_to_string(&main_path)
            {
                catalog.load_table_str("courtyard", diff, &text);
                catalog.loaded_files.push(main_path);
            }

            let named_path = root.join(format!(
                "dlc/580100_crimson_court/features/crimson_court/dungeons/courtyard/named.courtyard.{diff}.mash.darkest"
            ));
            if named_path.is_file()
                && let Ok(text) = fs::read_to_string(&named_path)
            {
                catalog.merge_named_str("courtyard", diff, &text);
                catalog.loaded_files.push(named_path);
            }
        }

        // 3. Color of Madness (`farm` / `farmstead`)
        let farm_path =
            root.join("dlc/735730_color_of_madness/dungeons/farm/farm.1.mash.darkest");
        if farm_path.is_file()
            && let Ok(text) = fs::read_to_string(&farm_path)
        {
            catalog.load_table_str("farm", 1, &text);
            catalog.loaded_files.push(farm_path);
        }

        catalog
    }

    /// Empty catalog with zero filesystem access (useful for deterministic tests and demo mode).
    pub fn empty() -> Self {
        Self::default()
    }

    pub fn is_loaded(&self) -> bool {
        !self.tables.is_empty() || !self.named_global.is_empty()
    }

    pub fn loaded_file_count(&self) -> usize {
        self.loaded_files.len()
    }

    pub fn table_count(&self) -> usize {
        self.tables.len()
    }

    /// Parse a full `*.mash.darkest` document and register it for `(dungeon_id, difficulty)`.
    pub fn load_table_str(&mut self, dungeon_id: &str, difficulty: i32, content: &str) {
        let canon = canonical_dungeon_id(dungeon_id).to_string();
        let parsed = parse_mash_table(content);
        for (name, variants) in &parsed.named {
            self.named_global
                .entry(name.clone())
                .or_default()
                .extend(variants.iter().cloned());
        }
        self.tables.insert((canon, difficulty), parsed);
    }

    /// Parse a `*.mash.darkest` supplement and merge ONLY its `named:` entries.
    pub fn merge_named_str(&mut self, dungeon_id: &str, difficulty: i32, content: &str) {
        let canon = canonical_dungeon_id(dungeon_id).to_string();
        let parsed = parse_mash_table(content);
        if parsed.named.is_empty() {
            return;
        }
        let entry = self.tables.entry((canon, difficulty)).or_default();
        for (name, variants) in parsed.named {
            entry
                .named
                .entry(name.clone())
                .or_default()
                .extend(variants.iter().cloned());
            self.named_global
                .entry(name)
                .or_default()
                .extend(variants);
        }
    }

    /// Resolve a map tile's predicted enemy encounter from save fields (`mash_type`,
    /// `mash_index`, `mash_name`) and quest `goal_ids`.
    #[allow(clippy::too_many_arguments)]
    pub fn resolve_tile_encounter(
        &self,
        dungeon_id: &str,
        difficulty: i32,
        area_kind: AreaKind,
        content: TileContent,
        mash_type: Option<i32>,
        mash_index: Option<i32>,
        mash_name: Option<&str>,
        goal_ids: &[String],
        loc: &GameLocalization,
    ) -> Option<EncounterInfo> {
        if !content.has_battle() {
            return None;
        }

        let table = self.find_table(dungeon_id, difficulty);

        // 1. Named encounter (`mash_name` set, e.g. mash_type == 3, DD quests, Courtyard, Shrieker, Tutorial)
        if let Some(name) = mash_name.map(str::trim).filter(|s| !s.is_empty()) {
            let variants = table
                .and_then(|t| t.named.get(name))
                .or_else(|| self.named_global.get(name));
            if let Some(list) = variants {
                let picked = mash_index
                    .and_then(|idx| usize::try_from(idx).ok())
                    .and_then(|idx| list.get(idx))
                    .or_else(|| list.first());
                if let Some(monster_ids) = picked {
                    return Some(build_encounter_info(
                        "named",
                        mash_index.filter(|&i| i >= 0),
                        Some(name.to_string()),
                        monster_ids,
                        loc,
                    ));
                }
            }
        }

        // 2. Indexed encounter (`mash_type` + `mash_index >= 0`)
        if let (Some(table), Some(raw_idx)) = (table, mash_index.filter(|&i| i >= 0)) {
            let idx = raw_idx as usize;
            let resolved = match mash_type {
                Some(0) => table.hall.get(idx).map(|m| ("hall", m)),
                Some(1) => table.room.get(idx).map(|m| ("room", m)),
                Some(2) => table.boss.get(idx).map(|m| ("boss", m)),
                Some(4) => table.stall.get(idx).map(|m| ("stall", m)),
                Some(5) => table.trap.get(idx).map(|m| ("trap", m)),
                None => {
                    if content.is_boss() {
                        table.boss.get(idx).map(|m| ("boss", m))
                    } else if area_kind == AreaKind::Room {
                        table.room.get(idx).map(|m| ("room", m))
                    } else {
                        table.hall.get(idx).map(|m| ("hall", m))
                    }
                }
                _ => None,
            };

            if let Some((kind_label, monster_ids)) = resolved {
                return Some(build_encounter_info(
                    kind_label,
                    Some(raw_idx),
                    None,
                    monster_ids,
                    loc,
                ));
            }
        }

        // 3. Fallback for Boss rooms when mash_index is unset: match quest `goal_ids` (e.g. `kill_hag_B`)
        if content.is_boss()
            && let Some(table) = table
            && let Some((boss_idx, monster_ids)) = find_boss_by_goals(table, goal_ids)
        {
            return Some(build_encounter_info(
                "boss",
                Some(boss_idx as i32),
                None,
                monster_ids,
                loc,
            ));
        }

        None
    }

    fn find_table(&self, dungeon_id: &str, difficulty: i32) -> Option<&DungeonMashTable> {
        let canon = canonical_dungeon_id(dungeon_id);
        if let Some(exact) = self.tables.get(&(canon.to_string(), difficulty)) {
            return Some(exact);
        }
        if canon == "darkestdungeon"
            && let Some(dd) = self.tables.get(&(canon.to_string(), 6))
        {
            return Some(dd);
        }
        if canon == "farm"
            && let Some(farm) = self.tables.get(&(canon.to_string(), 1))
        {
            return Some(farm);
        }

        // Fallback to nearest available difficulty for the same dungeon
        self.tables
            .iter()
            .filter(|((d, _), _)| d == canon)
            .min_by_key(|((_, diff), _)| (diff - difficulty).abs())
            .map(|(_, table)| table)
    }
}

/// Build an [`EncounterInfo`] with localized, first-seen aggregated enemy groups.
pub fn build_encounter_info(
    mash_type: &str,
    mash_index: Option<i32>,
    mash_name: Option<String>,
    monster_ids: &[String],
    loc: &GameLocalization,
) -> EncounterInfo {
    let mut enemies: Vec<EnemyGroup> = Vec::new();
    for raw_id in monster_ids {
        let name = loc.monster_name(raw_id);
        if let Some(existing) = enemies.iter_mut().find(|g| g.name == name) {
            existing.count += 1;
        } else {
            enemies.push(EnemyGroup {
                id: raw_id.clone(),
                name,
                count: 1,
            });
        }
    }

    let summary = enemies
        .iter()
        .map(|g| {
            if g.count > 1 {
                format!("{} ×{}", g.name, g.count)
            } else {
                g.name.clone()
            }
        })
        .collect::<Vec<_>>()
        .join("、");

    EncounterInfo {
        mash_type: mash_type.to_string(),
        mash_index,
        mash_name,
        monster_ids: monster_ids.to_vec(),
        enemies,
        summary,
    }
}

/// Parse a `*.mash.darkest` file into its indexed encounter tables.
pub fn parse_mash_table(content: &str) -> DungeonMashTable {
    let mut table = DungeonMashTable::default();

    for raw_line in content.lines() {
        let line = raw_line.split("//").next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        let Some((raw_cat, rest)) = line.split_once(':') else {
            continue;
        };
        let cat = raw_cat.trim();
        let tokens: Vec<&str> = rest.split_whitespace().collect();

        let mut name: Option<String> = None;
        let mut types: Vec<String> = Vec::new();
        let mut i = 0usize;
        while i < tokens.len() {
            match tokens[i] {
                ".name" => {
                    if let Some(&val) = tokens.get(i + 1)
                        && !val.starts_with('.')
                    {
                        name = Some(val.to_string());
                        i += 2;
                        continue;
                    }
                    i += 1;
                }
                ".types" => {
                    i += 1;
                    while i < tokens.len() && !tokens[i].starts_with('.') {
                        types.push(tokens[i].to_string());
                        i += 1;
                    }
                }
                _ => {
                    i += 1;
                }
            }
        }

        if types.is_empty() {
            continue;
        }

        match cat {
            "hall" => table.hall.push(types),
            "room" => table.room.push(types),
            "boss" => table.boss.push(types),
            "stall" => table.stall.push(types),
            "trap" => table.trap.push(types),
            "named" => {
                if let Some(entry_name) = name {
                    table.named.entry(entry_name).or_default().push(types);
                }
            }
            _ => {}
        }
    }

    table
}

fn find_boss_by_goals<'a>(
    table: &'a DungeonMashTable,
    goal_ids: &[String],
) -> Option<(usize, &'a Vec<String>)> {
    for goal in goal_ids {
        let Some(target) = goal.strip_prefix("kill_") else {
            continue;
        };
        let target_base = strip_tier_suffix(target);
        for (idx, monsters) in table.boss.iter().enumerate() {
            if monsters
                .iter()
                .any(|m| m == target || strip_tier_suffix(m) == target_base)
            {
                return Some((idx, monsters));
            }
        }
    }
    None
}

fn strip_tier_suffix(id: &str) -> &str {
    for suffix in ["_A", "_B", "_C", "_D", "_E"] {
        if let Some(base) = id.strip_suffix(suffix) {
            return base;
        }
    }
    id
}

fn canonical_dungeon_id(id: &str) -> &str {
    match id {
        "farmstead" => "farm",
        "crypt" => "crypts",
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE_WEALD_3: &str = r#"
// Sample Weald Lv.3 mash file
hall: .chance 1 .types rabid_dog_B rabid_dog_B
hall: .chance 2 .types ectoplasm_B ectoplasm_B crone_B .can_be_ambush true
room: .chance 1 .types fungal_bloat_B fungal_bloat_B fungal_artillery_B crone_B
room: .chance 1 .types spider_webber_B spider_webber_B spider_spitter_B spider_spitter_B
boss: .chance 1 .types cauldron_empty_B hag_B
boss: .chance 1 .types brigand_cutthroat_B brigand_cannon_B brigand_fuseman_B brigand_fusilier_B
named: .name crow_1 .types nest_B crow_B
"#;

    #[test]
    fn parses_mash_entries_and_resolves_by_type_index_and_name() {
        let mut catalog = MashCatalog::empty();
        catalog.load_table_str("weald", 3, SAMPLE_WEALD_3);

        let mut loc = GameLocalization::fallback_only();
        loc.load_xml_str(
            r#"<root><language id="schinese">
              <entry id="str_monstername_fungal_bloat_B"><![CDATA[真菌撕扯者]]></entry>
              <entry id="str_monstername_fungal_artillery_B"><![CDATA[真菌炮台]]></entry>
              <entry id="str_monstername_crone_B"><![CDATA[老巫妪]]></entry>
              <entry id="str_monstername_ectoplasm_B"><![CDATA[颤动胞质体]]></entry>
              <entry id="str_monstername_cauldron_empty_B"><![CDATA[大锅]]></entry>
              <entry id="str_monstername_hag_B"><![CDATA[女巫]]></entry>
              <entry id="str_monstername_nest_B"><![CDATA[尖叫魔鸟巢]]></entry>
              <entry id="str_monstername_crow_B"><![CDATA[尖叫魔]]></entry>
            </language></root>"#,
        );

        // Room battle (mash_type = 1, mash_index = 0)
        let room_enc = catalog
            .resolve_tile_encounter(
                "weald",
                3,
                AreaKind::Room,
                TileContent::BattleAndCurio,
                Some(1),
                Some(0),
                None,
                &[],
                &loc,
            )
            .expect("room encounter");
        assert_eq!(room_enc.mash_type, "room");
        assert_eq!(room_enc.mash_index, Some(0));
        assert_eq!(room_enc.summary, "真菌撕扯者 ×2、真菌炮台、老巫妪");
        assert_eq!(room_enc.enemies.len(), 3);
        assert_eq!(room_enc.enemies[0].count, 2);

        // Corridor battle (mash_type = 0, mash_index = 1)
        let hall_enc = catalog
            .resolve_tile_encounter(
                "weald",
                3,
                AreaKind::Corridor,
                TileContent::Battle,
                Some(0),
                Some(1),
                None,
                &[],
                &loc,
            )
            .expect("hall encounter");
        assert_eq!(hall_enc.mash_type, "hall");
        assert_eq!(hall_enc.summary, "颤动胞质体 ×2、老巫妪");

        // Named battle (mash_type = 3, mash_name = "crow_1")
        let named_enc = catalog
            .resolve_tile_encounter(
                "weald",
                3,
                AreaKind::Room,
                TileContent::Battle,
                Some(3),
                Some(0),
                Some("crow_1"),
                &[],
                &loc,
            )
            .expect("named encounter");
        assert_eq!(named_enc.mash_type, "named");
        assert_eq!(named_enc.mash_name.as_deref(), Some("crow_1"));
        assert_eq!(named_enc.summary, "尖叫魔鸟巢、尖叫魔");

        // Boss fallback via goal_ids when mash_index is unset
        let boss_enc = catalog
            .resolve_tile_encounter(
                "weald",
                3,
                AreaKind::Room,
                TileContent::BossBattle,
                Some(7),
                Some(-1),
                None,
                &["kill_hag_B".to_string()],
                &loc,
            )
            .expect("boss goal fallback");
        assert_eq!(boss_enc.mash_type, "boss");
        assert_eq!(boss_enc.summary, "大锅、女巫");

        // Cleared / non-battle tile must NOT produce an encounter even if stale mash_index exists
        let cleared = catalog.resolve_tile_encounter(
            "weald",
            3,
            AreaKind::Room,
            TileContent::EmptyRoom,
            Some(1),
            Some(0),
            None,
            &[],
            &loc,
        );
        assert!(cleared.is_none());
    }
}
