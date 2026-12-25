use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

use crate::dson::dd_hash_i32;
use crate::game::catalog::{
    self, canonical_curio_id, curio_catalog_by_hash, supply_hash_map,
};

/// Official PC Simplified Chinese (`schinese`) XML localization files relative to `game_dir`.
///
/// Base files are loaded first, followed by official DLC files. Console-only string tables
/// (`PSN`, `PSNCC`, `xb1`, `switch`, `iOS`, `apple_inapps`) are intentionally excluded so
/// PC terminology stays consistent with the desktop/Steam Deck game client.
const OFFICIAL_XML_REL_PATHS: &[&str] = &[
    // Base game
    "localization/heroes.string_table.xml",
    "localization/curios.string_table.xml",
    "localization/miscellaneous.string_table.xml",
    // Official DLCs
    "dlc/580100_crimson_court/localization/CC.string_table.xml",
    "dlc/702540_shieldbreaker/localization/shieldbreaker.string_table.xml",
    "dlc/735730_color_of_madness/localization/CoM.string_table.xml",
    "dlc/4964110_fires_edge/features/duelist/localization/duelist.string_table.xml",
    "dlc/4964110_fires_edge/features/runaway/localization/runaway.string_table.xml",
    "dlc/4964110_fires_edge/localization/rd.string_table.xml",
];

const TARGET_LANGUAGE: &str = "schinese";

/// Unified game terminology localization service.
///
/// Resolution strictly follows a 3-tier priority:
/// 1. Official Simplified Chinese (`schinese`) strings parsed from the game's XML files.
/// 2. Built-in Chinese fallback dictionary in [`crate::game::catalog`].
/// 3. Raw English identifier as the final fallback.
#[derive(Debug, Clone, Default)]
pub struct GameLocalization {
    loaded_files: Vec<PathBuf>,
    official_entry_count: usize,

    heroes: HashMap<String, String>,
    curio_titles: HashMap<String, String>,
    curio_descriptions: HashMap<String, String>,
    curio_tooltips: HashMap<String, String>,
    curio_id_by_hash: HashMap<i32, String>,
    dungeons: HashMap<String, String>,
    monsters: HashMap<String, String>,
    supplies: HashMap<String, String>,
    supply_id_by_hash: HashMap<i32, String>,
    inventory_titles: HashMap<String, String>,
    difficulties: HashMap<i32, String>,
    lengths: HashMap<i32, String>,
}

impl GameLocalization {
    /// Load official Simplified Chinese localization resources from `game_dir` (strictly read-only).
    /// When `game_dir` is `None` or XML files are unavailable, transparently falls back to the
    /// built-in Chinese dictionary and raw English IDs.
    pub fn from_game_dir(game_dir: Option<&Path>) -> Self {
        let mut loc = Self::default();
        let Some(root) = game_dir else {
            return loc;
        };

        for rel in OFFICIAL_XML_REL_PATHS {
            let full = root.join(rel);
            if !full.is_file() {
                continue;
            }
            if let Ok(xml) = fs::read_to_string(&full)
                && loc.load_xml_str(&xml) > 0
            {
                loc.loaded_files.push(full);
            }
        }

        loc
    }

    /// Create a localization instance backed only by built-in Chinese fallbacks and raw IDs
    /// (zero filesystem access; useful for deterministic unit tests and offline mode).
    pub fn fallback_only() -> Self {
        Self::default()
    }

    /// Ingest a single `*.string_table.xml` document for the `schinese` language block.
    /// Returns the number of entries parsed from this XML document.
    pub fn load_xml_str(&mut self, xml: &str) -> usize {
        let mut count = 0usize;
        parse_string_table_language(xml, TARGET_LANGUAGE, |id, raw_text| {
            let cleaned = normalize_game_text(&raw_text);
            if cleaned.is_empty() {
                return;
            }
            count += 1;
            self.ingest_entry(id, cleaned);
        });
        self.official_entry_count += count;
        count
    }

    pub fn has_official_localization(&self) -> bool {
        !self.loaded_files.is_empty() || self.official_entry_count > 0
    }

    pub fn loaded_file_count(&self) -> usize {
        self.loaded_files.len()
    }

    pub fn official_entry_count(&self) -> usize {
        self.official_entry_count
    }

    fn ingest_entry(&mut self, key: &str, value: String) {
        if let Some(hero_id) = key.strip_prefix("hero_class_name_") {
            if !hero_id.is_empty() {
                self.heroes.insert(hero_id.to_string(), value);
            }
            return;
        }

        if let Some(curio_id) = key.strip_prefix("str_curio_title_") {
            if !curio_id.is_empty() && curio_id != "nothing" {
                self.curio_id_by_hash
                    .insert(dd_hash_i32(curio_id), curio_id.to_string());
                self.curio_titles.insert(curio_id.to_string(), value);
            }
            return;
        }

        if let Some(curio_id) = key.strip_prefix("str_curio_content_") {
            if !curio_id.is_empty() && curio_id != "nothing" {
                self.curio_descriptions.insert(curio_id.to_string(), value);
            }
            return;
        }

        if let Some(curio_id) = key
            .strip_prefix("str_curio_tooltip_investigate_")
            .or_else(|| key.strip_prefix("curio_tooltip_investigate_"))
        {
            if !curio_id.is_empty() {
                self.curio_tooltips.insert(curio_id.to_string(), value);
            }
            return;
        }

        if let Some(dungeon_id) = key.strip_prefix("dungeon_name_") {
            if !dungeon_id.is_empty() {
                self.dungeons.insert(dungeon_id.to_string(), value);
            }
            return;
        }

        if let Some(monster_id) = key.strip_prefix("str_monstername_") {
            if !monster_id.is_empty() {
                self.monsters.insert(monster_id.to_string(), value);
            }
            return;
        }

        if let Some(rest) = key.strip_prefix("str_inventory_title_") {
            if rest.is_empty() {
                return;
            }
            self.inventory_titles
                .insert(rest.to_string(), value.clone());

            if rest == "provision" {
                self.supplies.insert("food".to_string(), value.clone());
                self.supplies.insert("provision".to_string(), value);
                self.supply_id_by_hash
                    .insert(dd_hash_i32("food"), "food".to_string());
                self.supply_id_by_hash
                    .insert(dd_hash_i32("provision"), "provision".to_string());
            } else if let Some(supply_id) = rest.strip_prefix("supply") {
                if !supply_id.is_empty() {
                    self.supply_id_by_hash
                        .insert(dd_hash_i32(supply_id), supply_id.to_string());
                    self.supplies.insert(supply_id.to_string(), value);
                }
            } else if let Some(estate_id) = rest.strip_prefix("estate") {
                if !estate_id.is_empty() {
                    self.supply_id_by_hash
                        .entry(dd_hash_i32(estate_id))
                        .or_insert_with(|| estate_id.to_string());
                    self.supplies.entry(estate_id.to_string()).or_insert(value);
                }
            } else if let Some(quest_id) = rest.strip_prefix("quest_item")
                && !quest_id.is_empty()
            {
                self.supply_id_by_hash
                    .entry(dd_hash_i32(quest_id))
                    .or_insert_with(|| quest_id.to_string());
            }
            return;
        }

        if let Some(diff_str) = key.strip_prefix("town_quest_difficulty_") {
            if let Ok(diff) = diff_str.parse::<i32>() {
                self.difficulties.insert(diff, value);
            }
            return;
        }

        if let Some(diff_str) = key.strip_prefix("str_difficulty_") {
            if let Ok(diff) = diff_str.parse::<i32>() {
                self.difficulties.entry(diff).or_insert(value);
            }
            return;
        }

        if let Some(len_str) = key.strip_prefix("town_quest_length_")
            && let Ok(len) = len_str.parse::<i32>()
        {
            self.lengths.insert(len, value);
        }
    }

    /// Resolve a hero class name:
    /// 1. Official `hero_class_name_<id>` -> 2. Built-in fallback -> 3. Raw `class_id`.
    pub fn hero_class_name(&self, class_id: &str) -> String {
        if let Some(official) = self.heroes.get(class_id) {
            return official.clone();
        }
        if let Some(fallback) = catalog::fallback_hero_class_name(class_id) {
            return fallback.to_string();
        }
        class_id.to_string()
    }

    /// Resolve a curio ID from its DSON `curio_prop` hash, searching both official XML
    /// `str_curio_title_*` keys and the built-in tactical catalog.
    pub fn curio_id_from_hash(&self, hash: i32) -> Option<&str> {
        if let Some(id) = self.curio_id_by_hash.get(&hash) {
            return Some(id.as_str());
        }
        curio_catalog_by_hash().get(&hash).map(|def| def.id)
    }

    /// Resolve a curio display name:
    /// 1. Official `str_curio_title_<id>` -> 2. Built-in fallback -> 3. Raw `curio_id`.
    pub fn curio_name(&self, curio_id: &str) -> String {
        let canon = canonical_curio_id(curio_id);
        if let Some(official) = self
            .curio_titles
            .get(canon)
            .or_else(|| self.curio_titles.get(curio_id))
        {
            return official.clone();
        }
        if let Some(fallback) = catalog::fallback_curio_name(canon)
            .or_else(|| catalog::fallback_curio_name(curio_id))
        {
            return fallback.to_string();
        }
        curio_id.to_string()
    }

    /// Resolve the official in-game curio flavor/description text (`str_curio_content_<id>`),
    /// falling back to its investigate tooltip (`str_curio_tooltip_investigate_<id>`) if present.
    pub fn curio_description(&self, curio_id: &str) -> Option<String> {
        let canon = canonical_curio_id(curio_id);
        self.curio_descriptions
            .get(canon)
            .or_else(|| self.curio_descriptions.get(curio_id))
            .or_else(|| self.curio_tooltips.get(canon))
            .or_else(|| self.curio_tooltips.get(curio_id))
            .cloned()
    }

    /// Resolve a supply or consumable provision name:
    /// 1. Official `str_inventory_title_supply*` / `provision` / `estate*`
    /// 2. Built-in fallback
    /// 3. Raw `supply_id`.
    pub fn supply_name(&self, supply_id: &str) -> String {
        let canonical = match supply_id {
            "aegis_scale" => "snake_scale",
            other => other,
        };
        if let Some(official) = self
            .supplies
            .get(supply_id)
            .or_else(|| self.supplies.get(canonical))
        {
            return official.clone();
        }
        let quest_key = format!("quest_item{supply_id}");
        if let Some(official) = self.inventory_titles.get(&quest_key) {
            return official.clone();
        }
        if let Some(fallback) = catalog::fallback_supply_name(supply_id)
            .or_else(|| catalog::fallback_supply_name(canonical))
        {
            return fallback.to_string();
        }
        supply_id.to_string()
    }

    /// Resolve a supply/item name from its DSON `item_id_hash` (used in `persist.curio_tracker.json`).
    pub fn supply_name_from_hash(&self, hash: i32) -> Option<String> {
        if let Some(id) = self.supply_id_by_hash.get(&hash) {
            return Some(self.supply_name(id));
        }
        supply_hash_map()
            .get(&hash)
            .map(|&(id, _)| self.supply_name(id))
    }

    /// Resolve a loot/inventory item name (`gold`, `heirloom`, `gem`, `quest_item`, `trinket`,
    /// `estate`, `shard`, `supply`, `provision`, etc.):
    /// 1. Official `str_inventory_title_*` -> 2. Built-in fallback -> 3. Raw ID (or type).
    pub fn loot_name(&self, item_type: &str, item_id: &str) -> String {
        let official = match item_type {
            "gold" => self.inventory_titles.get("gold"),
            "shard" => self.inventory_titles.get("shard"),
            "provision" => self.inventory_titles.get("provision"),
            _ => {
                let combined = format!("{item_type}{item_id}");
                self.inventory_titles
                    .get(&combined)
                    .or_else(|| {
                        if item_type == "estate" && item_id == "aegis_scale" {
                            self.inventory_titles.get("estatesnake_scale")
                        } else {
                            None
                        }
                    })
                    .or_else(|| {
                        if item_id.is_empty() {
                            self.inventory_titles.get(item_type)
                        } else {
                            None
                        }
                    })
            }
        };
        if let Some(name) = official {
            return name.clone();
        }
        if let Some(fallback) = catalog::fallback_loot_name(item_type, item_id) {
            return fallback.to_string();
        }
        if !item_id.is_empty() {
            item_id.to_string()
        } else {
            item_type.to_string()
        }
    }

    /// Resolve a dungeon region name:
    /// 1. Official `dungeon_name_<id>` -> 2. Built-in fallback -> 3. Raw `dungeon_id`.
    pub fn dungeon_name(&self, dungeon_id: &str) -> String {
        let xml_key = match dungeon_id {
            "farmstead" => "farm",
            other => other,
        };
        if let Some(official) = self
            .dungeons
            .get(xml_key)
            .or_else(|| self.dungeons.get(dungeon_id))
        {
            return official.clone();
        }
        if let Some(fallback) = catalog::fallback_dungeon_name(dungeon_id) {
            return fallback.to_string();
        }
        dungeon_id.to_string()
    }

    /// Resolve a monster/enemy name:
    /// 1. Official `str_monstername_<id>` (handling `_A`/`_B`/`_C`/`_D`/`_E` tier suffixes and legacy aliases)
    /// 2. Built-in fallback
    /// 3. Raw `monster_id`.
    pub fn monster_name(&self, monster_id: &str) -> String {
        if let Some(official) = self.monsters.get(monster_id) {
            return official.clone();
        }
        // Legacy Warrens mash typo (`carrion_eater_large_*` -> `carrion_eater_big_*`)
        if monster_id.contains("_large_") {
            let aliased = monster_id.replace("_large_", "_big_");
            if let Some(official) = self.monsters.get(&aliased) {
                return official.clone();
            }
        }
        let base = strip_monster_tier(monster_id);
        if base != monster_id
            && let Some(official) = self.monsters.get(base)
        {
            return official.clone();
        }
        for suffix in ["_A", "_B", "_C", "_D", "_E"] {
            let tiered = format!("{base}{suffix}");
            if let Some(official) = self.monsters.get(&tiered) {
                return official.clone();
            }
        }
        if let Some(fallback) = catalog::fallback_monster_name(monster_id)
            .or_else(|| catalog::fallback_monster_name(base))
        {
            return fallback.to_string();
        }
        monster_id.to_string()
    }

    /// Resolve expedition difficulty label:
    /// 1. Official `town_quest_difficulty_<n>` / `str_difficulty_<n>`
    /// 2. Built-in fallback
    /// 3. Raw numeric level string.
    pub fn difficulty_name(&self, difficulty: i32) -> String {
        if let Some(official) = self.difficulties.get(&difficulty) {
            return official.clone();
        }
        if let Some(fallback) = catalog::fallback_difficulty_name(difficulty) {
            return fallback.to_string();
        }
        difficulty.to_string()
    }

    /// Resolve expedition length label:
    /// 1. Official `town_quest_length_<n>` -> 2. Built-in fallback -> 3. Raw numeric string.
    pub fn length_name(&self, length: i32) -> String {
        if let Some(official) = self.lengths.get(&length) {
            return official.clone();
        }
        if let Some(fallback) = catalog::fallback_length_name(length) {
            return fallback.to_string();
        }
        length.to_string()
    }

    /// Resolve a quest type summary (project-authored tactical description, falling back to raw ID).
    pub fn quest_type_name(&self, quest_type: &str) -> String {
        if let Some(label) = catalog::fallback_quest_type_name(quest_type) {
            return label.to_string();
        }
        quest_type.to_string()
    }
}

// ============================================================================
// Lightweight Zero-Dependency Darkest Dungeon String-Table XML Parser
// ============================================================================

/// Parse all `<entry id="...">...</entry>` nodes inside `<language id="{target_lang}">` blocks.
fn parse_string_table_language<'a, F>(xml: &'a str, target_lang: &str, mut on_entry: F)
where
    F: FnMut(&'a str, String),
{
    let src = xml.strip_prefix('\u{FEFF}').unwrap_or(xml);
    let mut pos = 0usize;

    while let Some(lang_block) = find_next_language_block(src, &mut pos, target_lang) {
        parse_entries_in_block(lang_block, &mut on_entry);
    }
}

fn find_next_language_block<'a>(
    src: &'a str,
    pos: &mut usize,
    target_lang: &str,
) -> Option<&'a str> {
    let bytes = src.as_bytes();
    while *pos < bytes.len() {
        let rel = src[*pos..].find('<')?;
        let tag_start = *pos + rel;

        // Skip XML comments <!-- ... -->
        if src[tag_start..].starts_with("<!--") {
            if let Some(end_rel) = src[tag_start + 4..].find("-->") {
                *pos = tag_start + 4 + end_rel + 3;
                continue;
            } else {
                *pos = bytes.len();
                return None;
            }
        }

        // Skip CDATA blocks outside language tags
        if src[tag_start..].starts_with("<![CDATA[") {
            if let Some(end_rel) = src[tag_start + 9..].find("]]>") {
                *pos = tag_start + 9 + end_rel + 3;
                continue;
            } else {
                *pos = bytes.len();
                return None;
            }
        }

        if let Some(after_name) = match_open_tag_prefix(&src[tag_start..], "language") {
            let tag_end_rel = find_tag_close(&src[tag_start..])?;
            let attrs = &src[tag_start + after_name..tag_start + tag_end_rel];
            let body_start = tag_start + tag_end_rel + 1;
            let is_self_closing = attrs.trim_end().ends_with('/');
            if is_self_closing {
                *pos = body_start;
                continue;
            }

            let close_rel = find_closing_tag(&src[body_start..], "</language>")?;
            let body_end = body_start + close_rel;
            *pos = body_end + "</language>".len();

            if extract_attr(attrs, "id") == Some(target_lang) {
                return Some(&src[body_start..body_end]);
            }
        } else {
            *pos = tag_start + 1;
        }
    }
    None
}

fn parse_entries_in_block<'a, F>(block: &'a str, on_entry: &mut F)
where
    F: FnMut(&'a str, String),
{
    let mut pos = 0usize;
    while pos < block.len() {
        let Some(rel) = block[pos..].find('<') else {
            break;
        };
        let tag_start = pos + rel;

        if block[tag_start..].starts_with("<!--") {
            if let Some(end_rel) = block[tag_start + 4..].find("-->") {
                pos = tag_start + 4 + end_rel + 3;
                continue;
            }
            break;
        }

        if let Some(after_name) = match_open_tag_prefix(&block[tag_start..], "entry") {
            let Some(tag_end_rel) = find_tag_close(&block[tag_start..]) else {
                break;
            };
            let attrs = &block[tag_start + after_name..tag_start + tag_end_rel];
            let body_start = tag_start + tag_end_rel + 1;

            if attrs.trim_end().ends_with('/') {
                pos = body_start;
                continue;
            }

            let Some(close_rel) = find_closing_tag(&block[body_start..], "</entry>") else {
                break;
            };
            let body = &block[body_start..body_start + close_rel];
            pos = body_start + close_rel + "</entry>".len();

            if let Some(id) = extract_attr(attrs, "id") {
                let text = decode_xml_body(body);
                on_entry(id, text);
            }
        } else {
            pos = tag_start + 1;
        }
    }
}

/// Match `<tag_name` followed by whitespace, `>`, or `/`, returning the byte offset right after `tag_name`.
fn match_open_tag_prefix(s: &str, tag_name: &str) -> Option<usize> {
    let rest = s.strip_prefix('<')?.strip_prefix(tag_name)?;
    let next = rest.as_bytes().first().copied()?;
    if next.is_ascii_whitespace() || next == b'>' || next == b'/' {
        Some(1 + tag_name.len())
    } else {
        None
    }
}

/// Find the closing `>` of an XML opening tag while respecting single/double quoted attribute values.
fn find_tag_close(s: &str) -> Option<usize> {
    let mut quote: Option<u8> = None;
    for (i, b) in s.bytes().enumerate() {
        match quote {
            Some(q) if b == q => quote = None,
            Some(_) => {}
            None if b == b'"' || b == b'\'' => quote = Some(b),
            None if b == b'>' => return Some(i),
            None => {}
        }
    }
    None
}

/// Find a closing tag (e.g. `</entry>` or `</language>`) while skipping CDATA sections and comments.
fn find_closing_tag(s: &str, closing_tag: &str) -> Option<usize> {
    let mut pos = 0usize;
    while pos < s.len() {
        let rel = s[pos..].find('<')?;
        let idx = pos + rel;
        if s[idx..].starts_with(closing_tag) {
            return Some(idx);
        }
        if s[idx..].starts_with("<![CDATA[") {
            let end = s[idx + 9..].find("]]>")?;
            pos = idx + 9 + end + 3;
        } else if s[idx..].starts_with("<!--") {
            let end = s[idx + 4..].find("-->")?;
            pos = idx + 4 + end + 3;
        } else {
            pos = idx + 1;
        }
    }
    None
}

/// Extract an XML attribute value (e.g. `id="..."` or `id='...'`) from an attribute slice.
fn extract_attr<'a>(attrs: &'a str, name: &str) -> Option<&'a str> {
    let bytes = attrs.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        while i < bytes.len() && (bytes[i].is_ascii_whitespace() || bytes[i] == b'/') {
            i += 1;
        }
        let key_start = i;
        while i < bytes.len()
            && !bytes[i].is_ascii_whitespace()
            && bytes[i] != b'='
            && bytes[i] != b'/'
        {
            i += 1;
        }
        let key = &attrs[key_start..i];
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= bytes.len() || bytes[i] != b'=' {
            continue;
        }
        i += 1;
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= bytes.len() {
            break;
        }
        let quote = bytes[i];
        if quote != b'"' && quote != b'\'' {
            continue;
        }
        i += 1;
        let val_start = i;
        while i < bytes.len() && bytes[i] != quote {
            i += 1;
        }
        let val = &attrs[val_start..i];
        if i < bytes.len() {
            i += 1;
        }
        if key == name {
            return Some(val);
        }
    }
    None
}

/// Decode `<entry>` body content supporting one or more `<![CDATA[...]]>` blocks and XML entities.
fn decode_xml_body(body: &str) -> String {
    let mut out = String::with_capacity(body.len());
    let mut pos = 0usize;

    while pos < body.len() {
        if let Some(cdata_rel) = body[pos..].find("<![CDATA[") {
            let before = &body[pos..pos + cdata_rel];
            if !before.is_empty() {
                unescape_xml_entities_into(before, &mut out);
            }
            let cdata_start = pos + cdata_rel + "<![CDATA[".len();
            if let Some(end_rel) = body[cdata_start..].find("]]>") {
                out.push_str(&body[cdata_start..cdata_start + end_rel]);
                pos = cdata_start + end_rel + "]]>".len();
            } else {
                out.push_str(&body[cdata_start..]);
                break;
            }
        } else {
            unescape_xml_entities_into(&body[pos..], &mut out);
            break;
        }
    }

    out
}

fn unescape_xml_entities_into(input: &str, out: &mut String) {
    let mut rest = input;
    while let Some(amp) = rest.find('&') {
        out.push_str(&rest[..amp]);
        let after = &rest[amp + 1..];
        if let Some(semi) = after.find(';') {
            let ent = &after[..semi];
            let decoded = match ent {
                "amp" => Some('&'),
                "lt" => Some('<'),
                "gt" => Some('>'),
                "quot" => Some('"'),
                "apos" => Some('\''),
                _ if ent.starts_with("#x") || ent.starts_with("#X") => {
                    u32::from_str_radix(&ent[2..], 16)
                        .ok()
                        .and_then(char::from_u32)
                }
                _ if ent.starts_with('#') => ent[1..].parse::<u32>().ok().and_then(char::from_u32),
                _ => None,
            };
            if let Some(ch) = decoded {
                out.push(ch);
                rest = &after[semi + 1..];
                continue;
            }
        }
        out.push('&');
        rest = after;
    }
    out.push_str(rest);
}

fn strip_monster_tier(id: &str) -> &str {
    for suffix in ["_A", "_B", "_C", "_D", "_E"] {
        if let Some(base) = id.strip_suffix(suffix) {
            return base;
        }
    }
    id
}

/// Strip Darkest Dungeon inline `{colour_start|...}` / `{colour_end}` markup tags and trim.
fn normalize_game_text(raw: &str) -> String {
    let trimmed = raw.trim();
    if !trimmed.contains("{colour_") {
        return trimmed.to_string();
    }

    let mut out = String::with_capacity(trimmed.len());
    let mut rest = trimmed;
    while let Some(idx) = rest.find("{colour_") {
        out.push_str(&rest[..idx]);
        let after = &rest[idx..];
        if let Some(close) = after.find('}') {
            rest = &after[close + 1..];
        } else {
            out.push_str(after);
            rest = "";
            break;
        }
    }
    out.push_str(rest);
    out.trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_schinese_block_with_cdata_entities_comments_and_markup() {
        let sample = r#"<?xml version="1.0" encoding="UTF-8"?>
<root>
  <language id="english">
    <entry id="hero_class_name_hellion"><![CDATA[Hellion]]></entry>
    <entry id="str_curio_title_alchemy_table"><![CDATA[Alchemy Table]]></entry>
  </language>
  <!-- <language id="schinese"><entry id="hero_class_name_hellion">COMMENTED</entry></language> -->
  <language id='schinese'>
    <entry id="hero_class_name_hellion"><![CDATA[蛮族战士]]></entry>
    <entry id="str_curio_title_alchemy_table"><![CDATA[炼金桌]]></entry>
    <entry id="str_curio_content_alchemy_table"><![CDATA[一套部分完好的实验设备。]]></entry>
    <entry id="str_inventory_title_supplyshovel">铁铲 &amp; 工具</entry>
    <entry id="str_inventory_title_provision"><![CDATA[{colour_start|good}食物{colour_end}]]></entry>
    <entry id="str_monstername_necromancer_A"><![CDATA[死灵法师学徒]]></entry>
    <entry id="dungeon_name_crypts"><![CDATA[遗迹]]></entry>
    <entry id="town_quest_difficulty_3"><![CDATA[精英（3级）]]></entry>
    <entry id="town_quest_length_1"><![CDATA[小型]]></entry>
    <entry id="empty_self_closing" />
  </language>
</root>"#;

        let mut loc = GameLocalization::fallback_only();
        let parsed = loc.load_xml_str(sample);
        assert_eq!(parsed, 9);
        assert!(loc.has_official_localization());

        // Tier 1: official XML wins over built-in fallback
        assert_eq!(loc.hero_class_name("hellion"), "蛮族战士");
        assert_eq!(loc.curio_name("alchemy_table"), "炼金桌");
        assert_eq!(
            loc.curio_description("alchemy_table").as_deref(),
            Some("一套部分完好的实验设备。")
        );
        assert_eq!(loc.supply_name("shovel"), "铁铲 & 工具");
        assert_eq!(loc.supply_name("food"), "食物");
        assert_eq!(loc.monster_name("necromancer"), "死灵法师学徒");
        assert_eq!(loc.dungeon_name("crypts"), "遗迹");
        assert_eq!(loc.difficulty_name(3), "精英（3级）");
        assert_eq!(loc.length_name(1), "小型");

        // Tier 2: missing from XML falls back to built-in Chinese dictionary
        assert_eq!(loc.hero_class_name("crusader"), "十字军");
        assert_eq!(loc.curio_name("crate"), "木箱");
        assert_eq!(loc.supply_name("torch"), "火把");
        assert_eq!(loc.dungeon_name("weald"), "荒野");

        // Tier 3: unknown IDs fall back to raw English ID
        assert_eq!(loc.hero_class_name("mod_samurai"), "mod_samurai");
        assert_eq!(loc.curio_name("mod_mystery_box"), "mod_mystery_box");
        assert_eq!(loc.supply_name("mod_elixir"), "mod_elixir");
        assert_eq!(loc.dungeon_name("mod_abyss"), "mod_abyss");
        assert_eq!(loc.monster_name("mod_dragon"), "mod_dragon");
        assert_eq!(loc.loot_name("trinket", "mod_ring"), "mod_ring");
    }
}
