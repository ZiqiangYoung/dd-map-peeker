use std::collections::HashMap;
use std::sync::OnceLock;

use serde::Serialize;

use crate::dson::dd_hash_i32;

/// Risk classification for interacting with a curio.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CurioRisk {
    Safe,
    Caution,
    Danger,
    Quest,
}

#[derive(Debug, Clone, Copy)]
pub struct CurioDef {
    pub id: &'static str,
    pub name_zh: &'static str,
    pub tip: &'static str,
    pub recommended_supply: Option<&'static str>,
    pub alt_supply: Option<&'static str>,
    pub risk: CurioRisk,
}

/// Verified hash override for Weald eerie spiderweb (bandage -> loot).
pub const WEALD_SPIDERWEB_HASH: i32 = -2_101_263_498;

pub const CURIO_DEFS: &[CurioDef] = &[
    // Universal
    CurioDef {
        id: "crate",
        name_zh: "木箱",
        tip: "徒手安全开启",
        recommended_supply: None,
        alt_supply: None,
        risk: CurioRisk::Safe,
    },
    CurioDef {
        id: "discarded_pack",
        name_zh: "丢弃的背包",
        tip: "徒手安全开启（战利品/侦查）",
        recommended_supply: None,
        alt_supply: None,
        risk: CurioRisk::Safe,
    },
    CurioDef {
        id: "eldritch_altar",
        name_zh: "怪诞祭坛",
        tip: "圣水(消除负面怪癖！) / 徒手风险极高",
        recommended_supply: Some("holy_water"),
        alt_supply: None,
        risk: CurioRisk::Caution,
    },
    CurioDef {
        id: "heirloom_chest",
        name_zh: "传家宝宝箱",
        tip: "万能钥匙(大量传家宝) / 解毒剂(安全开)",
        recommended_supply: Some("skeleton_key"),
        alt_supply: Some("antivenom"),
        risk: CurioRisk::Safe,
    },
    CurioDef {
        id: "sack",
        name_zh: "麻袋",
        tip: "徒手安全开启",
        recommended_supply: None,
        alt_supply: None,
        risk: CurioRisk::Safe,
    },
    CurioDef {
        id: "sconce",
        name_zh: "壁灯",
        tip: "徒手直接拿火把",
        recommended_supply: None,
        alt_supply: None,
        risk: CurioRisk::Safe,
    },
    CurioDef {
        id: "shamblers_altar",
        name_zh: "蹒跚者祭坛",
        tip: "⚠ 极度危险：放入火把将立刻召唤 Boss 蹒跚者！",
        recommended_supply: None,
        alt_supply: None,
        risk: CurioRisk::Danger,
    },
    CurioDef {
        id: "stack_of_books",
        name_zh: "成堆的书",
        tip: "徒手有高风险(压力/怪癖)，火把会加巨额压力，建议跳过",
        recommended_supply: None,
        alt_supply: None,
        risk: CurioRisk::Caution,
    },
    CurioDef {
        id: "unlocked_strongbox",
        name_zh: "未上锁的保险箱",
        tip: "徒手开启完全安全",
        recommended_supply: None,
        alt_supply: None,
        risk: CurioRisk::Safe,
    },
    CurioDef {
        id: "locked_strongbox",
        name_zh: "上锁的保险箱",
        tip: "万能钥匙(高额战利品) / 铲子(撬开)",
        recommended_supply: Some("skeleton_key"),
        alt_supply: Some("shovel"),
        risk: CurioRisk::Safe,
    },
    CurioDef {
        id: "secret_stash",
        name_zh: "隐藏宝箱",
        tip: "★ 务必用万能钥匙！必出 3 颗珍稀宝石或先祖头颅",
        recommended_supply: Some("skeleton_key"),
        alt_supply: None,
        risk: CurioRisk::Safe,
    },
    CurioDef {
        id: "ancestors_knapsack",
        name_zh: "祖先的背包",
        tip: "徒手安全开启",
        recommended_supply: None,
        alt_supply: None,
        risk: CurioRisk::Safe,
    },
    // Ruins
    CurioDef {
        id: "alchemy_table",
        name_zh: "炼金术桌",
        tip: "草药(战利品) / 火把(火把值回满至100)",
        recommended_supply: Some("medicinal_herbs"),
        alt_supply: Some("torch"),
        risk: CurioRisk::Caution,
    },
    CurioDef {
        id: "altar_of_light",
        name_zh: "光明祭坛",
        tip: "圣水(全队强力伤害增益) / 徒手(普通增益)",
        recommended_supply: Some("holy_water"),
        alt_supply: None,
        risk: CurioRisk::Safe,
    },
    CurioDef {
        id: "bookshelf",
        name_zh: "书架",
        tip: "徒手(可能侦查/正负面怪癖/压力)",
        recommended_supply: None,
        alt_supply: None,
        risk: CurioRisk::Caution,
    },
    CurioDef {
        id: "confession_booth",
        name_zh: "忏悔室",
        tip: "圣水(大幅减压 -30) / 徒手易压力",
        recommended_supply: Some("holy_water"),
        alt_supply: None,
        risk: CurioRisk::Caution,
    },
    CurioDef {
        id: "decorative_urn",
        name_zh: "装饰瓮",
        tip: "圣水(丰厚战利品) / 铲子(易压力+怪癖)",
        recommended_supply: Some("holy_water"),
        alt_supply: None,
        risk: CurioRisk::Caution,
    },
    CurioDef {
        id: "holy_fountain",
        name_zh: "圣泉",
        tip: "圣水(大回血 + 大幅减压 + 清除流血瘟疫)",
        recommended_supply: Some("holy_water"),
        alt_supply: None,
        risk: CurioRisk::Safe,
    },
    CurioDef {
        id: "iron_maiden",
        name_zh: "铁处女",
        tip: "草药(安全获取战利品) / 徒手易得病",
        recommended_supply: Some("medicinal_herbs"),
        alt_supply: None,
        risk: CurioRisk::Caution,
    },
    CurioDef {
        id: "locked_display_cabinet",
        name_zh: "上锁的展示柜",
        tip: "万能钥匙(大量战利品) / 铲子(较少战利品)",
        recommended_supply: Some("skeleton_key"),
        alt_supply: Some("shovel"),
        risk: CurioRisk::Safe,
    },
    CurioDef {
        id: "locked_sarcophagus",
        name_zh: "上锁的石棺",
        tip: "万能钥匙 / 铲子(安全获取战利品)",
        recommended_supply: Some("skeleton_key"),
        alt_supply: Some("shovel"),
        risk: CurioRisk::Safe,
    },
    CurioDef {
        id: "sarcophagus",
        name_zh: "石棺",
        tip: "徒手(战利品或负面怪癖)",
        recommended_supply: None,
        alt_supply: None,
        risk: CurioRisk::Caution,
    },
    CurioDef {
        id: "suit_of_armor",
        name_zh: "盔甲",
        tip: "徒手安全(防御/闪避增益)",
        recommended_supply: None,
        alt_supply: None,
        risk: CurioRisk::Safe,
    },
    // Weald
    CurioDef {
        id: "ancient_coffin",
        name_zh: "古老的棺材",
        tip: "徒手安全(战利品或正面怪癖)",
        recommended_supply: None,
        alt_supply: None,
        risk: CurioRisk::Safe,
    },
    CurioDef {
        id: "beast_carcass",
        name_zh: "野兽尸体",
        tip: "草药(换取大量食物) / 徒手易得病",
        recommended_supply: Some("medicinal_herbs"),
        alt_supply: None,
        risk: CurioRisk::Caution,
    },
    CurioDef {
        id: "lost_luggage",
        name_zh: "遗落的行李",
        tip: "万能钥匙(大量战利品) / 解毒剂(安全开)",
        recommended_supply: Some("skeleton_key"),
        alt_supply: Some("antivenom"),
        risk: CurioRisk::Safe,
    },
    CurioDef {
        id: "mummified_remains",
        name_zh: "干尸残骸",
        tip: "绷带(安全战利品) / 徒手易染病",
        recommended_supply: Some("bandage"),
        alt_supply: None,
        risk: CurioRisk::Caution,
    },
    CurioDef {
        id: "old_tree",
        name_zh: "老树",
        tip: "解毒剂(安全战利品) / 徒手易中毒",
        recommended_supply: Some("antivenom"),
        alt_supply: None,
        risk: CurioRisk::Caution,
    },
    CurioDef {
        id: "pristine_fountain",
        name_zh: "清澈喷泉",
        tip: "圣水(大幅减压 -30) / 徒手(-20 压力)",
        recommended_supply: Some("holy_water"),
        alt_supply: None,
        risk: CurioRisk::Safe,
    },
    CurioDef {
        id: "shallow_grave",
        name_zh: "浅坟",
        tip: "铲子(大量宝石/传家宝) / 徒手极易染病",
        recommended_supply: Some("shovel"),
        alt_supply: None,
        risk: CurioRisk::Caution,
    },
    CurioDef {
        id: "travellers_tent",
        name_zh: "旅人帐篷",
        tip: "徒手(战利品 / 侦查 / 少量压力)",
        recommended_supply: None,
        alt_supply: None,
        risk: CurioRisk::Caution,
    },
    CurioDef {
        id: "troubling_effigy",
        name_zh: "令人不安的雕像",
        tip: "圣水(必出正面怪癖！) / 徒手易出负面",
        recommended_supply: Some("holy_water"),
        alt_supply: None,
        risk: CurioRisk::Caution,
    },
    // Warrens
    CurioDef {
        id: "bone_altar",
        name_zh: "骸骨祭坛",
        tip: "徒手极佳(全队强力攻击增益 + 回血 + 清除Debuff)",
        recommended_supply: None,
        alt_supply: None,
        risk: CurioRisk::Safe,
    },
    CurioDef {
        id: "dinner_cart",
        name_zh: "餐车",
        tip: "草药(大量食物+战利品) / 徒手易染病",
        recommended_supply: Some("medicinal_herbs"),
        alt_supply: None,
        risk: CurioRisk::Caution,
    },
    CurioDef {
        id: "makeshift_dining_table",
        name_zh: "临时餐桌",
        tip: "草药(安全食物+战利品) / 徒手易染病",
        recommended_supply: Some("medicinal_herbs"),
        alt_supply: None,
        risk: CurioRisk::Caution,
    },
    CurioDef {
        id: "moonshine_barrel",
        name_zh: "私酒桶",
        tip: "草药(强力伤害增益) / 徒手易中毒",
        recommended_supply: Some("medicinal_herbs"),
        alt_supply: None,
        risk: CurioRisk::Caution,
    },
    CurioDef {
        id: "occult_scrawlings",
        name_zh: "神秘涂鸦",
        tip: "⚠ 勿用圣水(减益！)，建议跳过或徒手赌正怪癖",
        recommended_supply: None,
        alt_supply: None,
        risk: CurioRisk::Caution,
    },
    CurioDef {
        id: "pile_of_bones",
        name_zh: "骨堆",
        tip: "圣水(安全获取战利品) / 徒手易染病",
        recommended_supply: Some("holy_water"),
        alt_supply: None,
        risk: CurioRisk::Caution,
    },
    CurioDef {
        id: "pile_of_scrolls",
        name_zh: "卷轴堆",
        tip: "火把(消除一个负面怪癖！)",
        recommended_supply: Some("torch"),
        alt_supply: None,
        risk: CurioRisk::Safe,
    },
    CurioDef {
        id: "rack_of_blades",
        name_zh: "刀架",
        tip: "绷带(安全战利品) / 徒手易流血",
        recommended_supply: Some("bandage"),
        alt_supply: None,
        risk: CurioRisk::Caution,
    },
    CurioDef {
        id: "sacrificial_stone",
        name_zh: "献祭石",
        tip: "高风险(大压力/怪癖)，建议跳过",
        recommended_supply: None,
        alt_supply: None,
        risk: CurioRisk::Danger,
    },
    // Cove
    CurioDef {
        id: "barnacle_crusted_chest",
        name_zh: "藤壶宝箱",
        tip: "铲子(安全开大量战利品) / 徒手易流血",
        recommended_supply: Some("shovel"),
        alt_supply: None,
        risk: CurioRisk::Caution,
    },
    CurioDef {
        id: "bas_relief",
        name_zh: "浅浮雕",
        tip: "徒手(67%正面怪癖 / 33%负面怪癖)，勿用铲子",
        recommended_supply: None,
        alt_supply: None,
        risk: CurioRisk::Caution,
    },
    CurioDef {
        id: "eerie_coral",
        name_zh: "诡异珊瑚",
        tip: "草药(消除一个负面怪癖！)",
        recommended_supply: Some("medicinal_herbs"),
        alt_supply: None,
        risk: CurioRisk::Safe,
    },
    CurioDef {
        id: "fish_idol",
        name_zh: "鱼人雕像",
        tip: "圣水(强力伤害增益) / 徒手易减益",
        recommended_supply: Some("holy_water"),
        alt_supply: None,
        risk: CurioRisk::Caution,
    },
    CurioDef {
        id: "giant_fish_carcass",
        name_zh: "巨鱼尸体",
        tip: "草药(大量宝石+食物) / 徒手易染病",
        recommended_supply: Some("medicinal_herbs"),
        alt_supply: None,
        risk: CurioRisk::Caution,
    },
    CurioDef {
        id: "giant_oyster",
        name_zh: "巨型牡蛎",
        tip: "铲子(高额战利品) / 狗粮(高额闪避增益)",
        recommended_supply: Some("shovel"),
        alt_supply: Some("dog_treats"),
        risk: CurioRisk::Caution,
    },
    CurioDef {
        id: "ship_figurehead",
        name_zh: "船首像",
        tip: "徒手安全(大幅减压或增益)",
        recommended_supply: None,
        alt_supply: None,
        risk: CurioRisk::Safe,
    },
    // Courtyard (Crimson Court)
    CurioDef {
        id: "bloodflowers",
        name_zh: "血花",
        tip: "铲子(战利品) / 圣水(少量压力恢复)",
        recommended_supply: Some("shovel"),
        alt_supply: Some("holy_water"),
        risk: CurioRisk::Caution,
    },
    CurioDef {
        id: "damned_fountain",
        name_zh: "受诅喷泉",
        tip: "圣水(大幅减压 -30) / 火把(易压力)",
        recommended_supply: Some("holy_water"),
        alt_supply: None,
        risk: CurioRisk::Caution,
    },
    CurioDef {
        id: "wine_crate",
        name_zh: "酒箱",
        tip: "铲子(获得柴火！) / 解毒剂(减压)",
        recommended_supply: Some("shovel"),
        alt_supply: Some("antivenom"),
        risk: CurioRisk::Safe,
    },
    CurioDef {
        id: "throbbing_hive",
        name_zh: "搏动蜂巢",
        tip: "火把(安全获取战利品) / 徒手易流血",
        recommended_supply: Some("torch"),
        alt_supply: None,
        risk: CurioRisk::Caution,
    },
    // Quest curios
    CurioDef {
        id: "chirurgeons_satchel",
        name_zh: "★任务药品(外科医生行囊)",
        tip: "直接拾取完成收集任务",
        recommended_supply: None,
        alt_supply: None,
        risk: CurioRisk::Quest,
    },
    CurioDef {
        id: "infected_corpse",
        name_zh: "★任务奇物(感染尸体)",
        tip: "使用任务道具激活",
        recommended_supply: None,
        alt_supply: None,
        risk: CurioRisk::Quest,
    },
    CurioDef {
        id: "holy_relic",
        name_zh: "★任务圣物",
        tip: "直接拾取完成收集任务",
        recommended_supply: None,
        alt_supply: None,
        risk: CurioRisk::Quest,
    },
    CurioDef {
        id: "grain_sack",
        name_zh: "★任务谷物袋",
        tip: "直接拾取完成收集任务",
        recommended_supply: None,
        alt_supply: None,
        risk: CurioRisk::Quest,
    },
    CurioDef {
        id: "ancient_relic",
        name_zh: "★任务遗物",
        tip: "直接拾取完成收集任务",
        recommended_supply: None,
        alt_supply: None,
        risk: CurioRisk::Quest,
    },
    CurioDef {
        id: "medicine_crate",
        name_zh: "★任务药箱",
        tip: "直接拾取完成收集任务",
        recommended_supply: None,
        alt_supply: None,
        risk: CurioRisk::Quest,
    },
    CurioDef {
        id: "pickaxe_crate",
        name_zh: "★任务镐箱",
        tip: "直接拾取完成收集任务",
        recommended_supply: None,
        alt_supply: None,
        risk: CurioRisk::Quest,
    },
    CurioDef {
        id: "corrupted_altar",
        name_zh: "★任务祭坛(净化)",
        tip: "使用任务圣物激活",
        recommended_supply: None,
        alt_supply: None,
        risk: CurioRisk::Quest,
    },
    CurioDef {
        id: "protective_ward",
        name_zh: "★任务结界",
        tip: "使用任务道具激活",
        recommended_supply: None,
        alt_supply: None,
        risk: CurioRisk::Quest,
    },
];

pub const WEALD_SPIDERWEB_DEF: CurioDef = CurioDef {
    id: "eerie_spiderweb",
    name_zh: "诡异的蜘蛛网",
    tip: "绷带(安全战利品)",
    recommended_supply: Some("bandage"),
    alt_supply: None,
    risk: CurioRisk::Caution,
};

pub fn curio_catalog_by_hash() -> &'static HashMap<i32, &'static CurioDef> {
    static CACHE: OnceLock<HashMap<i32, &'static CurioDef>> = OnceLock::new();
    CACHE.get_or_init(|| {
        let mut map = HashMap::with_capacity(CURIO_DEFS.len() + 1);
        for def in CURIO_DEFS {
            map.insert(dd_hash_i32(def.id), def);
        }
        map.insert(WEALD_SPIDERWEB_HASH, &WEALD_SPIDERWEB_DEF);
        map
    })
}

pub fn supply_hash_map() -> &'static HashMap<i32, (&'static str, &'static str)> {
    static CACHE: OnceLock<HashMap<i32, (&'static str, &'static str)>> = OnceLock::new();
    CACHE.get_or_init(|| {
        let items: &[(&str, &str)] = &[
            ("firewood", "柴火"),
            ("dog_treats", "狗粮"),
            ("shovel", "铲子"),
            ("bandage", "绷带"),
            ("antivenom", "解毒剂"),
            ("medicinal_herbs", "草药"),
            ("skeleton_key", "万能钥匙"),
            ("holy_water", "圣水"),
            ("torch", "火把"),
            ("laudanum", "鸦片酊"),
            ("the_blood", "猩红之血"),
            ("aegis_scale", "护盾鳞片"),
            ("food", "食物"),
        ];
        items
            .iter()
            .map(|&(id, zh)| (dd_hash_i32(id), (id, zh)))
            .collect()
    })
}

pub fn dungeon_name(id: &str) -> &'static str {
    match id {
        "crypts" => "遗迹 · Ruins",
        "weald" => "荒野 · Weald",
        "warrens" => "兽窟 · Warrens",
        "cove" => "海湾 · Cove",
        "darkestdungeon" => "极暗地牢 · Darkest Dungeon",
        "courtyard" => "庭院 · Courtyard",
        "farmstead" => "农庄 · Farmstead",
        "town" => "城镇 · Hamlet",
        _ => "未知区域",
    }
}

pub fn difficulty_name(diff: i32) -> &'static str {
    match diff {
        1 => "学徒 Lv.1",
        3 => "老兵 Lv.3",
        5 => "冠军 Lv.5",
        6 => "极暗 Lv.6",
        _ => "未知难度",
    }
}

pub fn length_name(len: i32) -> &'static str {
    match len {
        1 => "短型",
        2 => "中型",
        3 => "长型",
        4 => "史诗",
        _ => "未知长度",
    }
}

pub fn quest_type_name(qtype: &str) -> &'static str {
    match qtype {
        "explore" => "探索 90% 房间",
        "cleanse" => "清理全部房间战斗",
        "gather" => "收集任务物品",
        "activate" => "激活任务奇物",
        "kill_boss" => "击杀区域 Boss",
        "plot_quest" => "剧情远征",
        _ => "未知任务",
    }
}

pub fn hero_class_name(cls: &str) -> &'static str {
    match cls {
        "abomination" => "咒缚者",
        "antiquarian" => "古董商人",
        "arbalest" => "弩手",
        "bounty_hunter" => "赏金猎人",
        "crusader" => "十字军",
        "flagellant" => "苦修者",
        "grave_robber" => "盗墓贼",
        "hellion" => "恶棍",
        "highwayman" => "强盗",
        "houndmaster" => "训犬师",
        "jester" => "小丑",
        "leper" => "麻风剑客",
        "man_at_arms" => "老兵",
        "musketeer" => "火枪手",
        "occultist" => "神秘学者",
        "plague_doctor" => "瘟疫医生",
        "shieldbreaker" => "破盾者",
        "vestal" => "修女",
        "duelist" => "决斗家",
        "runaway" => "逃亡者",
        _ => "冒险者",
    }
}

pub fn supply_name(id: &str) -> &'static str {
    match id {
        "firewood" => "柴火",
        "dog_treats" => "狗粮",
        "shovel" => "铲子",
        "bandage" => "绷带",
        "antivenom" => "解毒剂",
        "medicinal_herbs" => "草药",
        "skeleton_key" => "万能钥匙",
        "holy_water" => "圣水",
        "torch" => "火把",
        "laudanum" => "鸦片酊",
        "the_blood" => "猩红之血",
        "aegis_scale" => "护盾鳞片",
        "spice" => "碎片尘埃",
        "food" => "食物",
        _ => "补给品",
    }
}

pub fn supply_icon(id: &str) -> &'static str {
    match id {
        "shovel" => "⛏",
        "skeleton_key" => "⚷",
        "holy_water" => "✦",
        "medicinal_herbs" => "❀",
        "bandage" => "✚",
        "antivenom" => "⚗",
        "torch" => "♨",
        "food" => "◈",
        "firewood" => "△",
        "dog_treats" => "★",
        "laudanum" => "◇",
        "the_blood" => "♦",
        "aegis_scale" => "⛨",
        _ => "•",
    }
}

pub fn ancestor_quote(torch: f32) -> &'static str {
    if torch <= 0.0 {
        "“漆黑之中，潜伏着连光都无法宽恕的古老噩梦。” — 先祖"
    } else if torch <= 25.0 {
        "“火光渐熄，阴影正窃窃私语着贪婪与疯狂。” — 先祖"
    } else if torch <= 50.0 {
        "“谨记：骄傲自满，乃是缓慢而阴险的杀手。” — 先祖"
    } else if torch <= 75.0 {
        "“明智的侦查与准备，是生还者唯一的护身符。” — 先祖"
    } else {
        "“火炬熊熊燃烧，前路虽险，尽在掌中。” — 先祖"
    }
}

pub const HAMLET_QUOTES: &[&str] = &[
    "“破败的城镇静候着下一批灵魂踏入深渊……” — 先祖",
    "“在驿站整顿好补给、火把与铲子，远征开启时此处将自动点亮。”",
];
