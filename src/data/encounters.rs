use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

use serde::Serialize;

use crate::data::locale::Locale;
use crate::data::{canonical_dungeon_id, canonical_monster_sprite_id, strip_tier_suffix};
use crate::expedition::{AreaKind, TileContent};

pub(crate) const MONSTER_DIRS: &[&str] = &[
    "monsters",
    "dlc/580100_crimson_court/features/crimson_court/monsters",
    "dlc/702540_shieldbreaker/monsters",
    "dlc/735730_color_of_madness/monsters",
];

const BASE_DUNGEONS: &[&str] = &[
    "crypts",
    "weald",
    "warrens",
    "cove",
    "darkestdungeon",
    "town",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum EncounterKind {
    Hall,
    Room,
    Boss,
    Named,
    Stall,
    Trap,
}

/// One enemy occupying ranks `rank ..= rank + span - 1` (1-based, front-to-back `1..=4`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct MonsterSlot {
    pub id: String,
    pub sprite_id: String,
    pub name: String,
    pub rank: u8,
    pub span: u8,
}

impl MonsterSlot {
    pub fn rank_end(&self) -> u8 {
        self.rank + self.span - 1
    }
}

/// Canonical, non-redundant predicted combat lineup for a tile.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Encounter {
    pub kind: EncounterKind,
    pub slots: Vec<MonsterSlot>,
    #[serde(skip)]
    pub monster_ids: Vec<String>,
}

impl Encounter {
    /// Human-readable grouped composition (e.g. `"真菌撕扯者 ×2、真菌炮台、老巫妪"`).
    pub fn summary(&self) -> String {
        let mut groups: Vec<(&str, usize)> = Vec::new();
        for slot in &self.slots {
            if let Some(g) = groups.iter_mut().find(|(name, _)| *name == slot.name) {
                g.1 += 1;
            } else {
                groups.push((slot.name.as_str(), 1));
            }
        }
        groups
            .into_iter()
            .map(|(name, count)| {
                if count > 1 {
                    format!("{name} ×{count}")
                } else {
                    name.to_string()
                }
            })
            .collect::<Vec<_>>()
            .join("、")
    }
}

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

/// Strictly read-only database of Darkest Dungeon encounter tables (`*.mash.darkest`)
/// and monster rank sizes (`*.info.darkest`).
#[derive(Debug, Clone, Default)]
pub struct EncounterDb {
    loaded_files: Vec<PathBuf>,
    tables: HashMap<(String, i32), DungeonMashTable>,
    named_global: HashMap<String, Vec<Vec<String>>>,
    monster_sizes: HashMap<String, u8>,
}

impl EncounterDb {
    pub fn from_game_dir(game_dir: Option<&Path>) -> Self {
        let mut db = Self::default();
        let Some(root) = game_dir else {
            return db;
        };

        for &dungeon in BASE_DUNGEONS {
            for diff in 1..=6 {
                let base_path = root.join(format!("dungeons/{dungeon}/{dungeon}.{diff}.mash.darkest"));
                if base_path.is_file()
                    && let Ok(text) = fs::read_to_string(&base_path)
                {
                    db.load_table_str(dungeon, diff, &text);
                    db.loaded_files.push(base_path);
                }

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
                        db.merge_named_str(dungeon, diff, &text);
                        db.loaded_files.push(sup);
                    }
                }
            }
        }

        for diff in 1..=6 {
            let main_path = root.join(format!(
                "dlc/580100_crimson_court/features/crimson_court/dungeons/courtyard/courtyard.{diff}.mash.darkest"
            ));
            if main_path.is_file()
                && let Ok(text) = fs::read_to_string(&main_path)
            {
                db.load_table_str("courtyard", diff, &text);
                db.loaded_files.push(main_path);
            }

            let named_path = root.join(format!(
                "dlc/580100_crimson_court/features/crimson_court/dungeons/courtyard/named.courtyard.{diff}.mash.darkest"
            ));
            if named_path.is_file()
                && let Ok(text) = fs::read_to_string(&named_path)
            {
                db.merge_named_str("courtyard", diff, &text);
                db.loaded_files.push(named_path);
            }
        }

        let farm_path =
            root.join("dlc/735730_color_of_madness/dungeons/farm/farm.1.mash.darkest");
        if farm_path.is_file()
            && let Ok(text) = fs::read_to_string(&farm_path)
        {
            db.load_table_str("farm", 1, &text);
            db.loaded_files.push(farm_path);
        }

        for dir in MONSTER_DIRS {
            db.load_monster_sizes(&root.join(dir));
        }
        db
    }

    fn load_monster_sizes(&mut self, dir: &Path) {
        let Ok(entries) = fs::read_dir(dir) else {
            return;
        };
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
                self.monster_sizes.insert(id.to_owned(), size);
                self.monster_sizes
                    .entry(canonical_monster_sprite_id(id))
                    .or_insert(size);
            }
        }
    }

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
        loc: &Locale,
    ) -> Option<Encounter> {
        if !content.has_battle() {
            return None;
        }

        let table = self.find_table(dungeon_id, difficulty);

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
                    return Some(build_encounter_with_sizes(
                        EncounterKind::Named,
                        monster_ids,
                        loc,
                        &self.monster_sizes,
                    ));
                }
            }
        }

        if let (Some(table), Some(raw_idx)) = (table, mash_index.filter(|&i| i >= 0)) {
            let idx = raw_idx as usize;
            let resolved = match mash_type {
                Some(0) => table.hall.get(idx).map(|m| (EncounterKind::Hall, m)),
                Some(1) => table.room.get(idx).map(|m| (EncounterKind::Room, m)),
                Some(2) => table.boss.get(idx).map(|m| (EncounterKind::Boss, m)),
                Some(4) => table.stall.get(idx).map(|m| (EncounterKind::Stall, m)),
                Some(5) => table.trap.get(idx).map(|m| (EncounterKind::Trap, m)),
                None => {
                    if content.is_boss() {
                        table.boss.get(idx).map(|m| (EncounterKind::Boss, m))
                    } else if area_kind == AreaKind::Room {
                        table.room.get(idx).map(|m| (EncounterKind::Room, m))
                    } else {
                        table.hall.get(idx).map(|m| (EncounterKind::Hall, m))
                    }
                }
                _ => None,
            };

            if let Some((kind, monster_ids)) = resolved {
                return Some(build_encounter_with_sizes(
                    kind,
                    monster_ids,
                    loc,
                    &self.monster_sizes,
                ));
            }
        }

        if content.is_boss() || mash_type == Some(2) {
            return self.resolve_boss_by_goals(dungeon_id, difficulty, goal_ids, loc);
        }

        None
    }

    pub fn resolve_boss_by_goals(
        &self,
        dungeon_id: &str,
        difficulty: i32,
        goal_ids: &[String],
        loc: &Locale,
    ) -> Option<Encounter> {
        let table = self.find_table(dungeon_id, difficulty)?;
        let monster_ids = find_boss_by_goals(table, goal_ids)?;
        Some(build_encounter_with_sizes(
            EncounterKind::Boss,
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
        self.tables
            .iter()
            .filter(|((d, _), _)| d == canon)
            .min_by_key(|((_, diff), _)| (diff - difficulty).abs())
            .map(|(_, table)| table)
    }
}

pub fn build_encounter(kind: EncounterKind, monster_ids: &[String], loc: &Locale) -> Encounter {
    build_encounter_with_sizes(kind, monster_ids, loc, &HashMap::new())
}

fn build_encounter_with_sizes(
    kind: EncounterKind,
    monster_ids: &[String],
    loc: &Locale,
    monster_sizes: &HashMap<String, u8>,
) -> Encounter {
    let mut slots = Vec::new();
    let mut rank = 1u8;
    for raw_id in monster_ids {
        if rank > 4 {
            break;
        }
        let sprite_id = canonical_monster_sprite_id(raw_id);
        let span = monster_sizes
            .get(raw_id)
            .or_else(|| monster_sizes.get(&sprite_id))
            .copied()
            .unwrap_or_else(|| fallback_monster_size(&sprite_id));
        if rank + span - 1 <= 4 {
            slots.push(MonsterSlot {
                id: raw_id.clone(),
                sprite_id,
                name: loc.monster_name(raw_id),
                rank,
                span,
            });
        }
        rank = rank.saturating_add(span);
    }

    Encounter {
        kind,
        slots,
        monster_ids: monster_ids.to_vec(),
    }
}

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
                _ => i += 1,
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
) -> Option<&'a Vec<String>> {
    kill_targets(goal_ids).find_map(|target| {
        table
            .boss
            .iter()
            .find(|monsters| encounter_matches_target(monsters, target))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ranks(enc: &Encounter) -> Vec<(&str, u8, u8, u8)> {
        enc.slots
            .iter()
            .map(|e| (e.sprite_id.as_str(), e.rank, e.rank_end(), e.span))
            .collect()
    }

    #[test]
    fn kill_goals_match_monster_bases_and_official_aliases() {
        for (goal, monster) in [
            ("kill_hag_A", "hag_B"),
            ("kill_formless_flesh_A", "formless_guard_A"),
            ("kill_drowned_crew_B", "drowned_captain_B"),
            ("kill_statue_C", "statue_head_C"),
            ("kill_ancestor_heart_D", "ancestor_small_D"),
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
    fn fallback_sizes_cover_partial_and_full_formations() {
        let loc = Locale::fallback_only();
        let encounter = |ids: &[&str]| {
            let ids: Vec<_> = ids.iter().map(|id| id.to_string()).collect();
            build_encounter(EncounterKind::Room, &ids, &loc)
        };
        let partial = encounter(&["unknown_A", "carrion_eater_large_B"]);
        assert_eq!(
            ranks(&partial),
            [("unknown", 1, 1, 1), ("carrion_eater_big", 2, 3, 2)]
        );
        assert_eq!(partial.slots[1].id, "carrion_eater_large_B");
        assert_eq!(
            ranks(&encounter(&["swine_prince_C", "swine_piglet_C"])),
            [("swine_prince", 1, 3, 3), ("swine_piglet", 4, 4, 1)]
        );
        assert_eq!(ranks(&encounter(&["countess_E"])), [("countess", 1, 4, 4)]);

        let overfull = encounter(&["ghoul_B", "cyst_D", "gargoyle_B"]);
        assert_eq!(ranks(&overfull), [("ghoul", 1, 2, 2)]);
        assert_eq!(overfull.monster_ids.len(), 3);
    }
}
