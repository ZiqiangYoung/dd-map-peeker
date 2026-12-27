use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

use crate::game::localization::GameLocalization;
use crate::game::model::{AreaKind, EncounterEnemy, EncounterInfo, EnemyGroup, TileContent};

pub(super) const MONSTER_DIRS: &[&str] = &[
    "monsters",
    "dlc/580100_crimson_court/features/crimson_court/monsters",
    "dlc/702540_shieldbreaker/monsters",
    "dlc/735730_color_of_madness/monsters",
];

/// Map a mash ID to the base monster directory, including legacy Warrens IDs.
pub fn canonical_monster_sprite_id(raw_id: &str) -> String {
    match strip_tier_suffix(raw_id) {
        "carrion_eater_large" => "carrion_eater_big",
        base => base,
    }
    .to_owned()
}

/// Official multi-rank monsters for demo mode and missing monster definitions.
fn fallback_monster_size(sprite_id: &str) -> u8 {
    match sprite_id {
        "ancestor_heart" | "ancestor_pod" | "countess" | "countess_F" | "galaxy" => 4,
        "cyst" | "drowned_captain" | "shuffler" | "swine_prince" => 3,
        "brigand_blood" | "carrion_eater_big" | "cauldron_empty" | "cauldron_full"
        | "corpse_large" | "crow" | "ectoplasm_large" | "fanatic" | "fishman_crabby" | "ghoul"
        | "hag" | "miller" | "nest" | "plowhorse" | "pyre_empty" | "pyre_full" | "shambler"
        | "siren" | "skeleton_captain" | "snake_big_adder" | "statue_head" | "swinetaur"
        | "templar_melee" | "templar_melee_mb" | "templar_ranged" | "templar_ranged_mb"
        | "thing" | "unclean_giant" => 2,
        _ => 1,
    }
}

fn parse_monster_size(text: &str) -> Option<u8> {
    text.lines().find_map(|line| {
        let line = line.split("//").next()?.trim();
        let mut fields = line.strip_prefix("display:")?.split_whitespace();
        fields.find(|&field| field == ".size")?;
        fields
            .next()?
            .parse()
            .ok()
            .filter(|size| (1..=4).contains(size))
    })
}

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
    monster_sizes: HashMap<String, u8>,
}

impl MashCatalog {
    /// Load base-game and official DLC encounter tables and monster sizes from `game_dir`.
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

        for dir in MONSTER_DIRS {
            catalog.load_monster_sizes(&root.join(dir));
        }
        catalog
    }

    fn load_monster_sizes(&mut self, dir: &Path) {
        let Ok(entries) = fs::read_dir(dir) else {
            return;
        };
        // Use a consistent tier as the fallback if definitions disagree.
        let mut entries: Vec<_> = entries.flatten().collect();
        entries.sort_by_cached_key(|entry| entry.file_name());
        for entry in entries {
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            if kind.is_dir() {
                self.load_monster_sizes(&entry.path());
            } else if kind.is_file()
                && let Some(id) = entry
                    .file_name()
                    .to_str()
                    .and_then(|s| s.strip_suffix(".info.darkest"))
                && let Ok(text) = fs::read_to_string(entry.path())
                && let Some(size) = parse_monster_size(&text)
            {
                // Prefer exact tier definitions, with a base lookup for aliases and missing tiers.
                self.monster_sizes.insert(id.to_owned(), size);
                self.monster_sizes
                    .entry(canonical_monster_sprite_id(id))
                    .or_insert(size);
            }
        }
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
                    return Some(build_encounter_info_with_sizes(
                        "named",
                        mash_index.filter(|&i| i >= 0),
                        Some(name.to_string()),
                        monster_ids,
                        loc,
                        &self.monster_sizes,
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
                return Some(build_encounter_info_with_sizes(
                    kind_label,
                    Some(raw_idx),
                    None,
                    monster_ids,
                    loc,
                    &self.monster_sizes,
                ));
            }
        }

        // 3. The Boss table can be selected even on an ordinary battle or a curio tile.
        if content.is_boss() || mash_type == Some(2) {
            return self.resolve_boss_by_goals(dungeon_id, difficulty, goal_ids, loc);
        }

        None
    }

    pub(super) fn resolve_boss_by_goals(
        &self,
        dungeon_id: &str,
        difficulty: i32,
        goal_ids: &[String],
        loc: &GameLocalization,
    ) -> Option<EncounterInfo> {
        let table = self.find_table(dungeon_id, difficulty)?;
        let (idx, monster_ids) = find_boss_by_goals(table, goal_ids)?;
        Some(build_encounter_info_with_sizes(
            "boss",
            Some(idx as i32),
            None,
            monster_ids,
            loc,
            &self.monster_sizes,
        ))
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

/// Build a localized encounter using the built-in monster sizes.
pub fn build_encounter_info(
    mash_type: &str,
    mash_index: Option<i32>,
    mash_name: Option<String>,
    monster_ids: &[String],
    loc: &GameLocalization,
) -> EncounterInfo {
    build_encounter_info_with_sizes(
        mash_type,
        mash_index,
        mash_name,
        monster_ids,
        loc,
        &HashMap::new(),
    )
}

fn build_encounter_info_with_sizes(
    mash_type: &str,
    mash_index: Option<i32>,
    mash_name: Option<String>,
    monster_ids: &[String],
    loc: &GameLocalization,
    monster_sizes: &HashMap<String, u8>,
) -> EncounterInfo {
    let mut enemies: Vec<EnemyGroup> = Vec::new();
    let mut formation = Vec::new();
    let mut rank_start = 1;
    for raw_id in monster_ids {
        let name = loc.monster_name(raw_id);
        if let Some(existing) = enemies.iter_mut().find(|g| g.name == name) {
            existing.count += 1;
        } else {
            enemies.push(EnemyGroup {
                id: raw_id.clone(),
                name: name.clone(),
                count: 1,
            });
        }

        // Keep aggregating the full summary even if a malformed mash exceeds four ranks.
        if rank_start > 4 {
            continue;
        }
        let sprite_id = canonical_monster_sprite_id(raw_id);
        let size = monster_sizes
            .get(raw_id)
            .or_else(|| monster_sizes.get(&sprite_id))
            .copied()
            .unwrap_or_else(|| fallback_monster_size(&sprite_id));
        let rank_end = rank_start + size - 1;
        if rank_end <= 4 {
            formation.push(EncounterEnemy {
                id: raw_id.clone(),
                sprite_id,
                name,
                rank_start,
                rank_end,
                size,
            });
        }
        rank_start = rank_end + 1;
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
        formation,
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

fn kill_targets(goal_ids: &[String]) -> impl Iterator<Item = &str> {
    goal_ids
        .iter()
        .filter_map(|goal| goal.strip_prefix("kill_"))
        .map(strip_tier_suffix)
        .filter(|target| !target.is_empty())
}

fn encounter_matches_target(monster_ids: &[String], target: &str) -> bool {
    monster_ids.iter().any(|id| {
        let base = strip_tier_suffix(id);
        base == target
            || matches!(
                (target, base),
                (
                    "formless_flesh",
                    "formless_guard" | "formless_melee" | "formless_ranged" | "formless_weak"
                ) | ("drowned_crew", "drowned_captain")
                    | ("statue", "statue_head")
                    | ("ancestor_heart", "ancestor_small")
                    | ("countess", "countess_F")
                    | ("sleeper", "galaxy")
            )
    })
}

pub fn encounter_matches_kill_goal(monster_ids: &[String], goal_ids: &[String]) -> bool {
    kill_targets(goal_ids).any(|target| encounter_matches_target(monster_ids, target))
}

pub fn mash_name_matches_kill_goal(mash_name: &str, goal_ids: &[String]) -> bool {
    let name = mash_name.trim();
    kill_targets(goal_ids).any(|target| match target {
        "crow" => name.starts_with("crow_"),
        "baron" => name.starts_with("named_baron_boss_"),
        "viscount" => name.starts_with("named_viscount_boss_"),
        "countess" => name.starts_with("named_countess_boss_"),
        "statue" => name.starts_with("named_statue_boss_"),
        "croc" => name.starts_with("named_croc_boss_"),
        _ => false,
    })
}

fn find_boss_by_goals<'a>(
    table: &'a DungeonMashTable,
    goal_ids: &[String],
) -> Option<(usize, &'a Vec<String>)> {
    kill_targets(goal_ids).find_map(|target| {
        table
            .boss
            .iter()
            .enumerate()
            .find(|(_, monsters)| encounter_matches_target(monsters, target))
    })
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

    fn ranks(enc: &EncounterInfo) -> Vec<(&str, u8, u8, u8)> {
        enc.formation
            .iter()
            .map(|e| (e.sprite_id.as_str(), e.rank_start, e.rank_end, e.size))
            .collect()
    }

    #[test]
    fn kill_goals_match_monster_bases_and_official_aliases() {
        for (goal, monster) in [
            ("kill_hag_A", "hag_B"),
            ("kill_formless_flesh_A", "formless_guard_A"),
            ("kill_formless_flesh_A", "formless_melee_A"),
            ("kill_formless_flesh_A", "formless_ranged_A"),
            ("kill_formless_flesh_A", "formless_weak_A"),
            ("kill_drowned_crew_B", "drowned_captain_B"),
            ("kill_statue_C", "statue_head_C"),
            ("kill_ancestor_heart_D", "ancestor_heart_D"),
            ("kill_ancestor_heart_D", "ancestor_small_D"),
            ("kill_countess_D", "countess"),
            ("kill_countess_D", "countess_F"),
            ("kill_sleeper", "galaxy"),
            ("kill_miller", "miller_A"),
        ] {
            assert!(
                encounter_matches_kill_goal(&[monster.into()], &[goal.into()]),
                "{goal} should match {monster}"
            );
        }
        assert!(!encounter_matches_kill_goal(
            &["croc_B".into()],
            &["croc_B".into(), "kill_baron_B".into()]
        ));
    }

    #[test]
    fn named_encounters_require_the_corresponding_kill_target() {
        for (goal, name) in [
            ("kill_crow_A", "crow_1"),
            ("kill_baron_B", "named_baron_boss_1"),
            ("kill_viscount_C", "named_viscount_boss_2"),
            ("kill_countess_D", "named_countess_boss_3"),
            ("kill_statue_C", "named_statue_boss_1"),
        ] {
            let goals = [goal.into()];
            assert!(mash_name_matches_kill_goal(name, &goals));
            assert!(!mash_name_matches_kill_goal("named_croc_boss_3", &goals));
        }
    }

    #[test]
    fn boss_table_without_index_resolves_alias_only_for_active_battles() {
        let mut catalog = MashCatalog::empty();
        catalog.load_table_str(
            "cove",
            3,
            "boss: .types siren_B\nboss: .types drowned_captain_B",
        );
        let resolve = |content| {
            catalog.resolve_tile_encounter(
                "cove",
                3,
                AreaKind::Room,
                content,
                Some(2),
                None,
                None,
                &["kill_drowned_crew_B".into()],
                &GameLocalization::fallback_only(),
            )
        };
        for content in [TileContent::Battle, TileContent::BattleAndCurio] {
            let encounter = resolve(content).unwrap();
            assert_eq!(encounter.mash_type, "boss");
            assert_eq!(encounter.mash_index, Some(1));
            assert_eq!(encounter.monster_ids, ["drowned_captain_B"]);
        }
        assert!(resolve(TileContent::Empty).is_none());
    }

    #[test]
    fn canonicalizes_only_known_tiers_and_legacy_aliases() {
        for suffix in ["", "_A", "_B", "_C", "_D", "_E"] {
            assert_eq!(
                canonical_monster_sprite_id(&format!("carrion_eater_large{suffix}")),
                "carrion_eater_big"
            );
        }
        assert_eq!(
            canonical_monster_sprite_id("ectoplasm_large_C"),
            "ectoplasm_large"
        );
        assert_eq!(
            canonical_monster_sprite_id("mod_A_guard_F"),
            "mod_A_guard_F"
        );
    }

    #[test]
    fn fallback_sizes_cover_partial_and_full_formations() {
        let loc = GameLocalization::fallback_only();
        let encounter = |ids: &[&str]| {
            let ids: Vec<_> = ids.iter().map(|id| id.to_string()).collect();
            build_encounter_info("room", None, None, &ids, &loc)
        };
        let partial = encounter(&["unknown_A", "carrion_eater_large_B"]);
        assert_eq!(
            ranks(&partial),
            [("unknown", 1, 1, 1), ("carrion_eater_big", 2, 3, 2)]
        );
        assert_eq!(partial.formation[1].id, "carrion_eater_large_B");
        assert_eq!(
            ranks(&encounter(&["swine_prince_C", "swine_piglet_C"])),
            [("swine_prince", 1, 3, 3), ("swine_piglet", 4, 4, 1)]
        );
        assert_eq!(ranks(&encounter(&["countess_E"])), [("countess", 1, 4, 4)]);

        let overfull = encounter(&["ghoul_B", "cyst_D", "gargoyle_B"]);
        assert_eq!(ranks(&overfull), [("ghoul", 1, 2, 2)]);
        assert_eq!(overfull.monster_ids.len(), 3);
        assert_eq!(overfull.enemies.len(), 3);
    }

    #[test]
    fn monster_info_overrides_fallback_sizes_in_base_game_and_dlc() {
        let root = std::env::temp_dir().join(format!(
            "dd-map-peeker-mash-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&root).unwrap();
        for (dir, id, size) in [
            ("monsters", "ghoul_B", 1),
            (
                "dlc/580100_crimson_court/features/crimson_court/monsters",
                "fanatic_A",
                3,
            ),
            ("dlc/702540_shieldbreaker/monsters", "snake_big_adder_A", 4),
            ("dlc/735730_color_of_madness/monsters", "thing_C", 1),
        ] {
            let path = root.join(dir).join(strip_tier_suffix(id)).join(id);
            fs::create_dir_all(&path).unwrap();
            fs::write(
                path.join(format!("{id}.info.darkest")),
                format!(
                    "// display: .size 2\nstats: .size 2\ndisplay: .foo 9 .size {size} // test\r\n"
                ),
            )
            .unwrap();
        }
        let mut catalog = MashCatalog::from_game_dir(Some(&root));
        fs::remove_dir_all(root).unwrap();
        catalog.load_table_str(
            "weald",
            3,
            "room: .types ghoul_B fanatic_A\nroom: .types snake_big_adder_A\nroom: .types thing_C",
        );
        let resolve = |index| {
            catalog
                .resolve_tile_encounter(
                    "weald",
                    3,
                    AreaKind::Room,
                    TileContent::Battle,
                    Some(1),
                    Some(index),
                    None,
                    &[],
                    &GameLocalization::fallback_only(),
                )
                .unwrap()
        };
        assert_eq!(
            ranks(&resolve(0)),
            [("ghoul", 1, 1, 1), ("fanatic", 2, 4, 3)]
        );
        assert_eq!(ranks(&resolve(1)), [("snake_big_adder", 1, 4, 4)]);
        assert_eq!(ranks(&resolve(2)), [("thing", 1, 1, 1)]);
        assert_eq!(parse_monster_size("display: .size 0"), None);
        assert_eq!(parse_monster_size("display: .size 5"), None);
    }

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
        assert_eq!(room_enc.formation[1].name, "真菌撕扯者");
        assert_eq!(
            ranks(&room_enc),
            [
                ("fungal_bloat", 1, 1, 1),
                ("fungal_bloat", 2, 2, 1),
                ("fungal_artillery", 3, 3, 1),
                ("crone", 4, 4, 1),
            ]
        );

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
        assert_eq!(ranks(&named_enc), [("nest", 1, 2, 2), ("crow", 3, 4, 2)]);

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
        assert_eq!(
            ranks(&boss_enc),
            [("cauldron_empty", 1, 2, 2), ("hag", 3, 4, 2)]
        );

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
