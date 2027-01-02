use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

use crate::data::curios::{canonical_curio_id, curio_by_hash, curio_by_id, supply_hash_map};
use crate::data::strip_tier_suffix;
use crate::dson::dd_hash_i32;

const OFFICIAL_XML_REL_PATHS: &[&str] = &[
    "localization/heroes.string_table.xml",
    "localization/curios.string_table.xml",
    "localization/miscellaneous.string_table.xml",
    "dlc/580100_crimson_court/localization/CC.string_table.xml",
    "dlc/702540_shieldbreaker/localization/shieldbreaker.string_table.xml",
    "dlc/735730_color_of_madness/localization/CoM.string_table.xml",
    "dlc/4964110_fires_edge/features/duelist/localization/duelist.string_table.xml",
    "dlc/4964110_fires_edge/features/runaway/localization/runaway.string_table.xml",
    "dlc/4964110_fires_edge/localization/rd.string_table.xml",
];

const TARGET_LANGUAGE: &str = "schinese";

/// Unified game terminology localization service (3-tier priority:
/// Official Simplified Chinese XML -> Built-in Chinese fallback -> Raw ID).
#[derive(Debug, Clone, Default)]
pub struct Locale {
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

impl Locale {
    pub fn from_game_dir(game_dir: Option<&Path>) -> Self {
        let mut loc = Self::default();
        let Some(root) = game_dir else {
            return loc;
        };

        for rel in OFFICIAL_XML_REL_PATHS {
            let full = root.join(rel);
            if full.is_file()
                && let Ok(xml) = fs::read_to_string(&full)
                && loc.load_xml_str(&xml) > 0
            {
                loc.loaded_files.push(full);
            }
        }
        loc
    }

    pub fn fallback_only() -> Self {
        Self::default()
    }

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

    pub fn has_official_strings(&self) -> bool {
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

    pub fn hero_class_name(&self, class_id: &str) -> String {
        if let Some(official) = self.heroes.get(class_id) {
            return official.clone();
        }
        fallback_hero_class_name(class_id)
            .unwrap_or(class_id)
            .to_string()
    }

    pub fn curio_id_from_hash(&self, hash: i32) -> Option<&str> {
        if let Some(id) = self.curio_id_by_hash.get(&hash) {
            return Some(id.as_str());
        }
        curio_by_hash(hash).map(|def| def.id)
    }

    pub fn curio_name(&self, curio_id: &str) -> String {
        let canon = canonical_curio_id(curio_id);
        if let Some(official) = self
            .curio_titles
            .get(canon)
            .or_else(|| self.curio_titles.get(curio_id))
        {
            return official.clone();
        }
        if let Some(def) = curio_by_id(canon).or_else(|| curio_by_id(curio_id)) {
            return def.fallback_name.to_string();
        }
        curio_id.to_string()
    }

    pub fn curio_description(&self, curio_id: &str) -> Option<String> {
        let canon = canonical_curio_id(curio_id);
        self.curio_descriptions
            .get(canon)
            .or_else(|| self.curio_descriptions.get(curio_id))
            .or_else(|| self.curio_tooltips.get(canon))
            .or_else(|| self.curio_tooltips.get(curio_id))
            .cloned()
    }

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
        fallback_supply_name(supply_id)
            .or_else(|| fallback_supply_name(canonical))
            .unwrap_or(supply_id)
            .to_string()
    }

    pub fn supply_name_from_hash(&self, hash: i32) -> Option<String> {
        if let Some(id) = self.supply_id_by_hash.get(&hash) {
            return Some(self.supply_name(id));
        }
        supply_hash_map()
            .get(&hash)
            .map(|&(id, _)| self.supply_name(id))
    }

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
                        (item_type == "estate" && item_id == "aegis_scale")
                            .then(|| self.inventory_titles.get("estatesnake_scale"))
                            .flatten()
                    })
                    .or_else(|| item_id.is_empty().then(|| self.inventory_titles.get(item_type)).flatten())
            }
        };
        if let Some(name) = official {
            return name.clone();
        }
        if let Some(fallback) = fallback_loot_name(item_type, item_id) {
            return fallback.to_string();
        }
        if !item_id.is_empty() {
            item_id.to_string()
        } else {
            item_type.to_string()
        }
    }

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
        fallback_dungeon_name(dungeon_id)
            .unwrap_or(dungeon_id)
            .to_string()
    }

    pub fn monster_name(&self, monster_id: &str) -> String {
        if let Some(official) = self.monsters.get(monster_id) {
            return official.clone();
        }
        if monster_id.contains("_large_") {
            let aliased = monster_id.replace("_large_", "_big_");
            if let Some(official) = self.monsters.get(&aliased) {
                return official.clone();
            }
        }
        let base = strip_tier_suffix(monster_id);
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
        fallback_monster_name(monster_id)
            .or_else(|| fallback_monster_name(base))
            .unwrap_or(monster_id)
            .to_string()
    }

    pub fn difficulty_name(&self, difficulty: i32) -> String {
        if let Some(official) = self.difficulties.get(&difficulty) {
            return official.clone();
        }
        fallback_difficulty_name(difficulty)
            .map(str::to_string)
            .unwrap_or_else(|| difficulty.to_string())
    }

    pub fn length_name(&self, length: i32) -> String {
        if let Some(official) = self.lengths.get(&length) {
            return official.clone();
        }
        fallback_length_name(length)
            .map(str::to_string)
            .unwrap_or_else(|| length.to_string())
    }

    pub fn quest_type_name(&self, quest_type: &str) -> String {
        fallback_quest_type_name(quest_type)
            .unwrap_or(quest_type)
            .to_string()
    }
}

// ============================================================================
// Built-in Chinese Fallback Dictionaries (Tier 2)
// ============================================================================

fn fallback_dungeon_name(id: &str) -> Option<&'static str> {
    match id {
        "crypts" => Some("遗迹"),
        "weald" => Some("荒野"),
        "warrens" => Some("兽窟"),
        "cove" => Some("海湾"),
        "darkestdungeon" => Some("极暗地牢"),
        "courtyard" => Some("庭院"),
        "farm" | "farmstead" => Some("农庄"),
        "town" => Some("小镇"),
        "tutorial" => Some("老路"),
        _ => None,
    }
}

fn fallback_difficulty_name(diff: i32) -> Option<&'static str> {
    match diff {
        1 => Some("学徒（1级）"),
        3 => Some("精英（3级）"),
        5 => Some("冠军（5级）"),
        6 => Some("极暗（6级）"),
        _ => None,
    }
}

fn fallback_length_name(len: i32) -> Option<&'static str> {
    match len {
        1 => Some("小型"),
        2 => Some("中型"),
        3 => Some("大型"),
        4 => Some("精疲力竭"),
        5 => Some("史诗"),
        _ => None,
    }
}

fn fallback_quest_type_name(qtype: &str) -> Option<&'static str> {
    match qtype {
        "explore" => Some("探索 90% 房间"),
        "cleanse" => Some("清理全部房间战斗"),
        "gather" => Some("收集任务物品"),
        "activate" => Some("激活任务奇物"),
        "kill_boss" | "kill_statue" | "kill_miller" | "kill_sleeper" => Some("击杀区域 Boss"),
        "plot_quest" => Some("剧情远征"),
        _ => None,
    }
}

fn fallback_hero_class_name(cls: &str) -> Option<&'static str> {
    match cls {
        "abomination" => Some("咒缚者"),
        "antiquarian" => Some("古董商人"),
        "arbalest" => Some("弩手"),
        "bounty_hunter" => Some("赏金猎人"),
        "crusader" => Some("十字军"),
        "flagellant" => Some("苦修者"),
        "grave_robber" => Some("盗墓贼"),
        "hellion" => Some("蛮族战士"),
        "highwayman" => Some("强盗"),
        "houndmaster" => Some("驯犬师"),
        "jester" => Some("小丑"),
        "leper" => Some("麻风剑客"),
        "man_at_arms" => Some("老兵"),
        "musketeer" => Some("火枪手"),
        "occultist" => Some("神秘学者"),
        "plague_doctor" => Some("瘟疫医生"),
        "shieldbreaker" => Some("破盾者"),
        "vestal" => Some("修女"),
        "duelist" => Some("决斗家"),
        "runaway" => Some("逃离者"),
        _ => None,
    }
}

fn fallback_supply_name(id: &str) -> Option<&'static str> {
    match id {
        "firewood" => Some("木柴"),
        "dog_treats" => Some("狗粮"),
        "shovel" => Some("铁铲"),
        "bandage" => Some("绷带"),
        "antivenom" => Some("解毒剂"),
        "medicinal_herbs" => Some("药草"),
        "skeleton_key" => Some("万能钥匙"),
        "holy_water" => Some("圣水"),
        "torch" => Some("火把"),
        "laudanum" => Some("鸦片酊"),
        "the_blood" => Some("血酿"),
        "the_cure" => Some("解药"),
        "snake_scale" | "aegis_scale" => Some("护体之鳞"),
        "spice" => Some("碎片尘埃"),
        "rope" => Some("绳索"),
        "food" | "provision" => Some("食物"),
        _ => None,
    }
}

fn fallback_loot_name(item_type: &str, item_id: &str) -> Option<&'static str> {
    match (item_type, item_id) {
        ("gold", _) => Some("金币"),
        ("shard", _) => Some("彗星碎片"),
        ("provision", _) => Some("食物"),
        ("supply", id) | ("estate", id) => fallback_supply_name(id),
        ("heirloom", "bust") => Some("雕像"),
        ("heirloom", "portrait") => Some("画像"),
        ("heirloom", "deed") => Some("地契"),
        ("heirloom", "crest") => Some("纹章"),
        ("heirloom", "blueprint") => Some("蓝图"),
        ("heirloom", "memory") => Some("记忆"),
        ("heirloom", "urn") => Some("先祖的瓮"),
        ("gem", "citrine") => Some("黄水晶"),
        ("gem", "jade") => Some("翡翠"),
        ("gem", "onyx") => Some("玛瑙"),
        ("gem", "emerald") => Some("绿宝石"),
        ("gem", "sapphire") => Some("蓝宝石"),
        ("gem", "ruby") => Some("红宝石"),
        ("gem", "ancient_idol") => Some("黄麻挂毯"),
        ("gem", "trapezohedron") => Some("谜一般的多方晶体"),
        ("gem", "antiqrelicsmall") => Some("小古董"),
        ("gem", "antiqrelic") => Some("稀有古董"),
        ("gem", "pewrelic") => Some("神圣的板凳碎片"),
        ("quest_item", "holy_relic") => Some("神圣的遗物"),
        ("quest_item", "grain_sack") => Some("谷物袋"),
        ("quest_item", "medicines") => Some("药物"),
        ("quest_item", "ancestors_crate") => Some("先祖的遗物"),
        ("quest_item", "pickaxe") => Some("鹤嘴锄"),
        ("quest_item", "beacon_light") => Some("赞颂之手"),
        _ => None,
    }
}

fn fallback_monster_name(id: &str) -> Option<&'static str> {
    match id {
        "necromancer" => Some("死灵法师"),
        "prophet" => Some("先知"),
        "hag" => Some("老巫婆"),
        "brigand_cannon" => Some("强盗火炮"),
        "swine_prince" => Some("猪人王子"),
        "formless_flesh" => Some("无形血肉"),
        "siren" => Some("海妖"),
        "drowned_crew" => Some("溺亡船员"),
        "collector" => Some("收藏家"),
        "shambler" => Some("跛行者"),
        "fanatic" => Some("狂热者"),
        "baron" => Some("男爵"),
        "viscount" => Some("子爵"),
        "countess" => Some("伯爵夫人"),
        "miller" => Some("磨坊主"),
        "sleeper" => Some("沉睡者"),
        "thing_from_the_stars" | "thing" => Some("星际来客"),
        "skeleton_common" => Some("骸骨乌合之众"),
        "skeleton_defender" => Some("骸骨防御者"),
        "skeleton_arbalist" => Some("骸骨弩手"),
        "skeleton_courtier" => Some("骸骨侍臣"),
        "skeleton_captain" => Some("骸骨队长"),
        "skeleton_spearman" => Some("骸骨矛兵"),
        "skeleton_bearer" => Some("骸骨旗手"),
        "cultist_brawler" => Some("邪教徒斗士"),
        "cultist_witch" => Some("邪教徒侍僧"),
        "gargoyle" => Some("石像鬼"),
        "ghoul" => Some("食尸鬼"),
        "madman" => Some("疯子"),
        "spider_webber" => Some("结网蛛"),
        "spider_spitter" => Some("喷毒蛛"),
        "maggot" => Some("蛆虫"),
        "brigand_cutthroat" => Some("强盗割喉者"),
        "brigand_fusilier" => Some("强盗火枪手"),
        "brigand_blood" => Some("强盗嗜血者"),
        "fungal_bloat" => Some("真菌撕扯者"),
        "fungal_artillery" => Some("真菌炮台"),
        "crone" => Some("老巫妪"),
        "rabid_dog" => Some("食人疯犬"),
        "ectoplasm" => Some("胞质体"),
        "ectoplasm_large" => Some("大型胞质体"),
        "unclean_giant" => Some("污秽巨人"),
        _ => None,
    }
}

// ============================================================================
// Lightweight Zero-Dependency Darkest Dungeon String-Table XML Parser
// ============================================================================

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

        if src[tag_start..].starts_with("<!--") {
            if let Some(end_rel) = src[tag_start + 4..].find("-->") {
                *pos = tag_start + 4 + end_rel + 3;
                continue;
            }
            *pos = bytes.len();
            return None;
        }

        if src[tag_start..].starts_with("<![CDATA[") {
            if let Some(end_rel) = src[tag_start + 9..].find("]]>") {
                *pos = tag_start + 9 + end_rel + 3;
                continue;
            }
            *pos = bytes.len();
            return None;
        }

        if let Some(after_name) = match_open_tag_prefix(&src[tag_start..], "language") {
            let tag_end_rel = find_tag_close(&src[tag_start..])?;
            let attrs = &src[tag_start + after_name..tag_start + tag_end_rel];
            let body_start = tag_start + tag_end_rel + 1;
            if attrs.trim_end().ends_with('/') {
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
                on_entry(id, decode_xml_body(body));
            }
        } else {
            pos = tag_start + 1;
        }
    }
}

fn match_open_tag_prefix(s: &str, tag_name: &str) -> Option<usize> {
    let rest = s.strip_prefix('<')?.strip_prefix(tag_name)?;
    let next = rest.as_bytes().first().copied()?;
    (next.is_ascii_whitespace() || next == b'>' || next == b'/').then_some(1 + tag_name.len())
}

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

        let mut loc = Locale::fallback_only();
        assert_eq!(loc.load_xml_str(sample), 9);
        assert!(loc.has_official_strings());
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
    }
}
