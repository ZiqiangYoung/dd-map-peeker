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

/// Project-authored tactical knowledge for a curio, paired with a built-in Chinese
/// fallback name used only when the game's official XML localization is unavailable
/// (or intentionally omits a title, as with instant-loot props like `crate`/`sconce`).
#[derive(Debug, Clone, Copy)]
pub struct CurioDef {
    pub id: &'static str,
    pub fallback_name_zh: &'static str,
    pub tip: &'static str,
    pub recommended_supply: Option<&'static str>,
    pub alt_supply: Option<&'static str>,
    pub risk: CurioRisk,
}

/// Map legacy/informal curio IDs to their canonical game `curio_prop` / XML IDs.
pub fn canonical_curio_id(id: &str) -> &str {
    match id {
        "bone_altar" => "skull_altar",
        "rack_of_blades" => "knife_rack",
        "ship_figurehead" => "ships_figurehead",
        "eerie_spiderweb" => "cosmic_spiderweb",
        "bloodflowers" => "cc_bloodflower",
        "damned_fountain" => "cc_damned_fountain",
        "wine_crate" => "cc_wine_crate",
        "throbbing_hive" => "cc_hive",
        other => other,
    }
}

pub const CURIO_DEFS: &[CurioDef] = &[
    // Universal
    CurioDef {
        id: "crate",
        fallback_name_zh: "木箱",
        tip: "徒手安全开启",
        recommended_supply: None,
        alt_supply: None,
        risk: CurioRisk::Safe,
    },
    CurioDef {
        id: "discarded_pack",
        fallback_name_zh: "丢弃的背包",
        tip: "徒手安全开启（战利品/侦查）",
        recommended_supply: None,
        alt_supply: None,
        risk: CurioRisk::Safe,
    },
    CurioDef {
        id: "eldritch_altar",
        fallback_name_zh: "旧神祭坛",
        tip: "圣水(消除负面怪癖！) / 徒手风险极高",
        recommended_supply: Some("holy_water"),
        alt_supply: None,
        risk: CurioRisk::Caution,
    },
    CurioDef {
        id: "heirloom_chest",
        fallback_name_zh: "传家宝箱",
        tip: "万能钥匙(最多祖产) / 解毒剂(较多祖产) / 徒手可能流血或中毒",
        recommended_supply: Some("skeleton_key"),
        alt_supply: Some("antivenom"),
        risk: CurioRisk::Safe,
    },
    CurioDef {
        id: "sack",
        fallback_name_zh: "麻袋",
        tip: "徒手安全开启",
        recommended_supply: None,
        alt_supply: None,
        risk: CurioRisk::Safe,
    },
    CurioDef {
        id: "sconce",
        fallback_name_zh: "壁灯",
        tip: "徒手直接拿火把",
        recommended_supply: None,
        alt_supply: None,
        risk: CurioRisk::Safe,
    },
    CurioDef {
        id: "shamblers_altar",
        fallback_name_zh: "“跛行者”祭坛",
        tip: "⚠ 极度危险：放入火把将立刻召唤 Boss 跛行者！",
        recommended_supply: None,
        alt_supply: None,
        risk: CurioRisk::Danger,
    },
    CurioDef {
        id: "stack_of_books",
        fallback_name_zh: "书堆",
        tip: "徒手有高风险(压力/怪癖)，火把会加巨额压力，建议跳过",
        recommended_supply: None,
        alt_supply: None,
        risk: CurioRisk::Caution,
    },
    CurioDef {
        id: "unlocked_strongbox",
        fallback_name_zh: "未上锁的保险箱",
        tip: "徒手有 75% 概率获得战利品，25% 概率中毒",
        recommended_supply: None,
        alt_supply: None,
        risk: CurioRisk::Caution,
    },
    CurioDef {
        id: "locked_strongbox",
        fallback_name_zh: "锁上的箱子",
        tip: "万能钥匙(高额战利品) / 铁铲(可能损坏战利品)",
        recommended_supply: Some("skeleton_key"),
        alt_supply: Some("shovel"),
        risk: CurioRisk::Safe,
    },
    CurioDef {
        id: "secret_stash",
        fallback_name_zh: "古老的神器",
        tip: "★ 务必用万能钥匙！必出 3 颗珍稀宝石或先祖头颅",
        recommended_supply: Some("skeleton_key"),
        alt_supply: None,
        risk: CurioRisk::Safe,
    },
    CurioDef {
        id: "ancestors_knapsack",
        fallback_name_zh: "祖先的背包",
        tip: "徒手安全开启",
        recommended_supply: None,
        alt_supply: None,
        risk: CurioRisk::Safe,
    },
    // Ruins
    CurioDef {
        id: "alchemy_table",
        fallback_name_zh: "炼金桌",
        tip: "药草(战利品) / 火把(火把值回满至100)",
        recommended_supply: Some("medicinal_herbs"),
        alt_supply: Some("torch"),
        risk: CurioRisk::Caution,
    },
    CurioDef {
        id: "altar_of_light",
        fallback_name_zh: "光明祭坛",
        tip: "圣水(全队强力伤害增益) / 徒手(普通增益)",
        recommended_supply: Some("holy_water"),
        alt_supply: None,
        risk: CurioRisk::Safe,
    },
    CurioDef {
        id: "bookshelf",
        fallback_name_zh: "书架",
        tip: "徒手(可能侦查/正负面怪癖/压力)",
        recommended_supply: None,
        alt_supply: None,
        risk: CurioRisk::Caution,
    },
    CurioDef {
        id: "confession_booth",
        fallback_name_zh: "告解室",
        tip: "圣水(大幅减压 -30) / 徒手易压力",
        recommended_supply: Some("holy_water"),
        alt_supply: None,
        risk: CurioRisk::Caution,
    },
    CurioDef {
        id: "decorative_urn",
        fallback_name_zh: "装饰瓮",
        tip: "圣水(丰厚战利品) / 铁铲(易压力+怪癖)",
        recommended_supply: Some("holy_water"),
        alt_supply: None,
        risk: CurioRisk::Caution,
    },
    CurioDef {
        id: "holy_fountain",
        fallback_name_zh: "圣泉",
        tip: "徒手(财物或治疗) / 圣水(大量回血、减压、清除流血和瘟疫)",
        recommended_supply: Some("holy_water"),
        alt_supply: None,
        risk: CurioRisk::Safe,
    },
    CurioDef {
        id: "iron_maiden",
        fallback_name_zh: "铁处女",
        tip: "药草(安全获取战利品) / 徒手易得病",
        recommended_supply: Some("medicinal_herbs"),
        alt_supply: None,
        risk: CurioRisk::Caution,
    },
    CurioDef {
        id: "locked_display_cabinet",
        fallback_name_zh: "锁上的陈列柜",
        tip: "万能钥匙(大量战利品) / 铁铲(较少战利品)",
        recommended_supply: Some("skeleton_key"),
        alt_supply: Some("shovel"),
        risk: CurioRisk::Safe,
    },
    CurioDef {
        id: "locked_sarcophagus",
        fallback_name_zh: "锁住的石棺",
        tip: "万能钥匙 / 铁铲(安全获取战利品)",
        recommended_supply: Some("skeleton_key"),
        alt_supply: Some("shovel"),
        risk: CurioRisk::Safe,
    },
    CurioDef {
        id: "sarcophagus",
        fallback_name_zh: "石棺",
        tip: "徒手(战利品或负面怪癖)",
        recommended_supply: None,
        alt_supply: None,
        risk: CurioRisk::Caution,
    },
    CurioDef {
        id: "suit_of_armor",
        fallback_name_zh: "一套盔甲",
        tip: "徒手安全(防御/闪避增益)",
        recommended_supply: None,
        alt_supply: None,
        risk: CurioRisk::Safe,
    },
    // Weald
    CurioDef {
        id: "ancient_coffin",
        fallback_name_zh: "古老的棺材",
        tip: "徒手安全(战利品或正面怪癖)",
        recommended_supply: None,
        alt_supply: None,
        risk: CurioRisk::Safe,
    },
    CurioDef {
        id: "beast_carcass",
        fallback_name_zh: "野兽尸骸",
        tip: "药草(换取大量食物) / 徒手易得病",
        recommended_supply: Some("medicinal_herbs"),
        alt_supply: None,
        risk: CurioRisk::Caution,
    },
    CurioDef {
        id: "cosmic_spiderweb",
        fallback_name_zh: "诡异的蛛网",
        tip: "绷带(安全战利品)",
        recommended_supply: Some("bandage"),
        alt_supply: None,
        risk: CurioRisk::Caution,
    },
    CurioDef {
        id: "lost_luggage",
        fallback_name_zh: "被弃下的行李",
        tip: "万能钥匙(大量战利品) / 解毒剂(安全开)",
        recommended_supply: Some("skeleton_key"),
        alt_supply: Some("antivenom"),
        risk: CurioRisk::Safe,
    },
    CurioDef {
        id: "mummified_remains",
        fallback_name_zh: "木乃伊化的尸体",
        tip: "绷带(安全战利品) / 徒手易染病",
        recommended_supply: Some("bandage"),
        alt_supply: None,
        risk: CurioRisk::Caution,
    },
    CurioDef {
        id: "old_tree",
        fallback_name_zh: "老树",
        tip: "解毒剂(安全战利品) / 徒手易中毒",
        recommended_supply: Some("antivenom"),
        alt_supply: None,
        risk: CurioRisk::Caution,
    },
    CurioDef {
        id: "pristine_fountain",
        fallback_name_zh: "未被污染的喷泉",
        tip: "圣水(大幅减压 -30) / 徒手(-20 压力)",
        recommended_supply: Some("holy_water"),
        alt_supply: None,
        risk: CurioRisk::Safe,
    },
    CurioDef {
        id: "shallow_grave",
        fallback_name_zh: "浅浅的坟墓",
        tip: "铁铲(大量宝石/传家宝) / 徒手极易染病",
        recommended_supply: Some("shovel"),
        alt_supply: None,
        risk: CurioRisk::Caution,
    },
    CurioDef {
        id: "travellers_tent",
        fallback_name_zh: "旅行者的帐篷",
        tip: "徒手(战利品 / 侦查 / 少量压力)",
        recommended_supply: None,
        alt_supply: None,
        risk: CurioRisk::Caution,
    },
    CurioDef {
        id: "troubling_effigy",
        fallback_name_zh: "令人不安的模像",
        tip: "圣水(必出正面怪癖！) / 徒手易出负面",
        recommended_supply: Some("holy_water"),
        alt_supply: None,
        risk: CurioRisk::Caution,
    },
    // Warrens
    CurioDef {
        id: "skull_altar",
        fallback_name_zh: "骨之祭坛",
        tip: "徒手极佳(全队强力攻击增益 + 回血 + 清除Debuff)",
        recommended_supply: None,
        alt_supply: None,
        risk: CurioRisk::Safe,
    },
    CurioDef {
        id: "dinner_cart",
        fallback_name_zh: "“餐车”",
        tip: "药草(大量食物+战利品) / 徒手易染病",
        recommended_supply: Some("medicinal_herbs"),
        alt_supply: None,
        risk: CurioRisk::Caution,
    },
    CurioDef {
        id: "makeshift_dining_table",
        fallback_name_zh: "拼凑的餐桌",
        tip: "药草(安全食物+战利品) / 徒手易染病",
        recommended_supply: Some("medicinal_herbs"),
        alt_supply: None,
        risk: CurioRisk::Caution,
    },
    CurioDef {
        id: "moonshine_barrel",
        fallback_name_zh: "私酿酒桶",
        tip: "药草(强力伤害增益) / 徒手易中毒",
        recommended_supply: Some("medicinal_herbs"),
        alt_supply: None,
        risk: CurioRisk::Caution,
    },
    CurioDef {
        id: "occult_scrawlings",
        fallback_name_zh: "神秘涂画",
        tip: "⚠ 勿用圣水(减益！)，建议跳过或徒手赌正怪癖",
        recommended_supply: None,
        alt_supply: None,
        risk: CurioRisk::Caution,
    },
    CurioDef {
        id: "pile_of_bones",
        fallback_name_zh: "骸骨堆",
        tip: "圣水(安全获取战利品) / 徒手易染病",
        recommended_supply: Some("holy_water"),
        alt_supply: None,
        risk: CurioRisk::Caution,
    },
    CurioDef {
        id: "pile_of_scrolls",
        fallback_name_zh: "一堆卷轴",
        tip: "火把(消除一个负面怪癖！)",
        recommended_supply: Some("torch"),
        alt_supply: None,
        risk: CurioRisk::Safe,
    },
    CurioDef {
        id: "knife_rack",
        fallback_name_zh: "刀架",
        tip: "绷带(安全战利品) / 徒手易流血",
        recommended_supply: Some("bandage"),
        alt_supply: None,
        risk: CurioRisk::Caution,
    },
    CurioDef {
        id: "sacrificial_stone",
        fallback_name_zh: "献祭石碑",
        tip: "高风险(大压力/怪癖)，建议跳过",
        recommended_supply: None,
        alt_supply: None,
        risk: CurioRisk::Danger,
    },
    // Cove
    CurioDef {
        id: "barnacle_crusted_chest",
        fallback_name_zh: "藤壶覆盖的箱子",
        tip: "铁铲(安全开大量战利品) / 徒手易流血",
        recommended_supply: Some("shovel"),
        alt_supply: None,
        risk: CurioRisk::Caution,
    },
    CurioDef {
        id: "bas_relief",
        fallback_name_zh: "浮雕",
        tip: "徒手(67%正面怪癖 / 33%负面怪癖)，勿用铁铲",
        recommended_supply: None,
        alt_supply: None,
        risk: CurioRisk::Caution,
    },
    CurioDef {
        id: "eerie_coral",
        fallback_name_zh: "怪诞的珊瑚",
        tip: "药草(消除一个负面怪癖！)",
        recommended_supply: Some("medicinal_herbs"),
        alt_supply: None,
        risk: CurioRisk::Safe,
    },
    CurioDef {
        id: "fish_idol",
        fallback_name_zh: "鱼面神像",
        tip: "圣水(强力伤害增益) / 徒手易减益",
        recommended_supply: Some("holy_water"),
        alt_supply: None,
        risk: CurioRisk::Caution,
    },
    CurioDef {
        id: "giant_fish_carcass",
        fallback_name_zh: "鱼类尸骸",
        tip: "药草(大量宝石+食物) / 徒手易染病",
        recommended_supply: Some("medicinal_herbs"),
        alt_supply: None,
        risk: CurioRisk::Caution,
    },
    CurioDef {
        id: "giant_oyster",
        fallback_name_zh: "巨型砗磲",
        tip: "铁铲(高额战利品) / 狗粮(高额闪避增益)",
        recommended_supply: Some("shovel"),
        alt_supply: Some("dog_treats"),
        risk: CurioRisk::Caution,
    },
    CurioDef {
        id: "ships_figurehead",
        fallback_name_zh: "艏饰像",
        tip: "徒手安全(大幅减压或增益)",
        recommended_supply: None,
        alt_supply: None,
        risk: CurioRisk::Safe,
    },
    CurioDef {
        id: "brackish_tidepool",
        fallback_name_zh: "黑色的潮水潭",
        tip: "解毒剂(减压 + 抗性增益) / 徒手易染病",
        recommended_supply: Some("antivenom"),
        alt_supply: None,
        risk: CurioRisk::Caution,
    },
    // Courtyard (Crimson Court)
    CurioDef {
        id: "cc_bloodflower",
        fallback_name_zh: "血之花",
        tip: "铁铲(祖产+战利品) / 勿用圣水(加压)",
        recommended_supply: Some("shovel"),
        alt_supply: None,
        risk: CurioRisk::Caution,
    },
    CurioDef {
        id: "cc_damned_fountain",
        fallback_name_zh: "可憎的喷泉",
        tip: "圣水(大幅减压 -30) / 火把(易压力)",
        recommended_supply: Some("holy_water"),
        alt_supply: None,
        risk: CurioRisk::Caution,
    },
    CurioDef {
        id: "cc_wine_crate",
        fallback_name_zh: "酒箱",
        tip: "铁铲(获得木柴！) / 解毒剂(减压)",
        recommended_supply: Some("shovel"),
        alt_supply: Some("antivenom"),
        risk: CurioRisk::Safe,
    },
    CurioDef {
        id: "cc_hive",
        fallback_name_zh: "害虫密布的虫巢",
        tip: "火把(安全获取战利品) / 徒手易流血",
        recommended_supply: Some("torch"),
        alt_supply: None,
        risk: CurioRisk::Caution,
    },
    CurioDef {
        id: "cc_bone_pile",
        fallback_name_zh: "诡异骨堆",
        tip: "绷带(安全战利品) / 徒手易流血",
        recommended_supply: Some("bandage"),
        alt_supply: None,
        risk: CurioRisk::Caution,
    },
    CurioDef {
        id: "cc_egg_cluster",
        fallback_name_zh: "悸动的虫茧",
        tip: "火把(大幅减压 -30) / 徒手易召唤虫群",
        recommended_supply: Some("torch"),
        alt_supply: None,
        risk: CurioRisk::Caution,
    },
    CurioDef {
        id: "cc_food_cart",
        fallback_name_zh: "被遗忘的佳肴",
        tip: "药草(大量食物) / 徒手易染病",
        recommended_supply: Some("medicinal_herbs"),
        alt_supply: None,
        risk: CurioRisk::Caution,
    },
    CurioDef {
        id: "cc_hammer_game",
        fallback_name_zh: "令人不安的消遣之物",
        tip: "铁铲(战利品) / 徒手易加压",
        recommended_supply: Some("shovel"),
        alt_supply: None,
        risk: CurioRisk::Caution,
    },
    CurioDef {
        id: "cc_shrew_elder",
        fallback_name_zh: "干瘦的被逐女",
        tip: "血酿(3 件饰品) / 徒手易加压",
        recommended_supply: Some("the_blood"),
        alt_supply: None,
        risk: CurioRisk::Caution,
    },
    CurioDef {
        id: "cc_shrew_hooded",
        fallback_name_zh: "遮掩的被逐者",
        tip: "血酿(2 件饰品) / 徒手易加压",
        recommended_supply: Some("the_blood"),
        alt_supply: None,
        risk: CurioRisk::Caution,
    },
    CurioDef {
        id: "cc_treasure_chest",
        fallback_name_zh: "遗失的宝箱",
        tip: "万能钥匙(祖产和战利品) / 徒手(饰品、宝石和战利品)",
        recommended_supply: Some("skeleton_key"),
        alt_supply: None,
        risk: CurioRisk::Safe,
    },
    // Quest curios (official prop IDs)
    CurioDef {
        id: "reliquary",
        fallback_name_zh: "圣物匣",
        tip: "直接拾取完成收集任务",
        recommended_supply: None,
        alt_supply: None,
        risk: CurioRisk::Quest,
    },
    CurioDef {
        id: "foodstuff_crate",
        fallback_name_zh: "存食物的板条箱",
        tip: "直接拾取完成收集任务",
        recommended_supply: None,
        alt_supply: None,
        risk: CurioRisk::Quest,
    },
    CurioDef {
        id: "shipment_crates",
        fallback_name_zh: "先祖收集的文物",
        tip: "直接拾取完成收集任务",
        recommended_supply: None,
        alt_supply: None,
        risk: CurioRisk::Quest,
    },
    CurioDef {
        id: "chirurgeons_satchel",
        fallback_name_zh: "医生的手提包",
        tip: "直接拾取完成收集任务",
        recommended_supply: None,
        alt_supply: None,
        risk: CurioRisk::Quest,
    },
    CurioDef {
        id: "infected_corpse",
        fallback_name_zh: "被感染的尸体",
        tip: "使用任务道具激活",
        recommended_supply: None,
        alt_supply: None,
        risk: CurioRisk::Quest,
    },
    CurioDef {
        id: "corrupted_altar",
        fallback_name_zh: "被腐化的祭坛",
        tip: "使用任务圣物激活",
        recommended_supply: None,
        alt_supply: None,
        risk: CurioRisk::Quest,
    },
    CurioDef {
        id: "protective_ward",
        fallback_name_zh: "守护石",
        tip: "使用任务道具激活",
        recommended_supply: None,
        alt_supply: None,
        risk: CurioRisk::Quest,
    },
    CurioDef {
        id: "animalistic_shrine",
        fallback_name_zh: "兽性神龛",
        tip: "使用任务道具激活",
        recommended_supply: None,
        alt_supply: None,
        risk: CurioRisk::Quest,
    },
    CurioDef {
        id: "cc_wine_crate_quest",
        fallback_name_zh: "“酿酒师储备”",
        tip: "任务目标：收集血酿储备",
        recommended_supply: None,
        alt_supply: None,
        risk: CurioRisk::Quest,
    },
    CurioDef {
        id: "cc_hive_quest",
        fallback_name_zh: "害虫密布的虫巢",
        tip: "使用火把焚烧完成任务",
        recommended_supply: Some("torch"),
        alt_supply: None,
        risk: CurioRisk::Quest,
    },
    CurioDef {
        id: "beacon",
        fallback_name_zh: "铁王冠",
        tip: "使用赞颂之手点亮完成任务",
        recommended_supply: None,
        alt_supply: None,
        risk: CurioRisk::Quest,
    },
    CurioDef {
        id: "goal_strongbox",
        fallback_name_zh: "大保险箱",
        tip: "徒手开启完成任务",
        recommended_supply: None,
        alt_supply: None,
        risk: CurioRisk::Quest,
    },
    // Legacy quest IDs kept for backwards compatibility
    CurioDef {
        id: "holy_relic",
        fallback_name_zh: "神圣的遗物",
        tip: "直接拾取完成收集任务",
        recommended_supply: None,
        alt_supply: None,
        risk: CurioRisk::Quest,
    },
    CurioDef {
        id: "grain_sack",
        fallback_name_zh: "谷物袋",
        tip: "直接拾取完成收集任务",
        recommended_supply: None,
        alt_supply: None,
        risk: CurioRisk::Quest,
    },
    CurioDef {
        id: "ancient_relic",
        fallback_name_zh: "先祖的遗物",
        tip: "直接拾取完成收集任务",
        recommended_supply: None,
        alt_supply: None,
        risk: CurioRisk::Quest,
    },
    CurioDef {
        id: "medicine_crate",
        fallback_name_zh: "药物箱",
        tip: "直接拾取完成收集任务",
        recommended_supply: None,
        alt_supply: None,
        risk: CurioRisk::Quest,
    },
    CurioDef {
        id: "pickaxe_crate",
        fallback_name_zh: "鹤嘴锄箱",
        tip: "直接拾取完成收集任务",
        recommended_supply: None,
        alt_supply: None,
        risk: CurioRisk::Quest,
    },
];

pub fn curio_catalog_by_id() -> &'static HashMap<&'static str, &'static CurioDef> {
    static CACHE: OnceLock<HashMap<&'static str, &'static CurioDef>> = OnceLock::new();
    CACHE.get_or_init(|| {
        let mut map = HashMap::with_capacity(CURIO_DEFS.len());
        for def in CURIO_DEFS {
            map.insert(def.id, def);
        }
        map
    })
}

pub fn curio_tactic_by_id(id: &str) -> Option<&'static CurioDef> {
    let canon = canonical_curio_id(id);
    curio_catalog_by_id()
        .get(canon)
        .or_else(|| curio_catalog_by_id().get(id))
        .copied()
}

pub fn curio_catalog_by_hash() -> &'static HashMap<i32, &'static CurioDef> {
    static CACHE: OnceLock<HashMap<i32, &'static CurioDef>> = OnceLock::new();
    CACHE.get_or_init(|| {
        let mut map = HashMap::with_capacity(CURIO_DEFS.len());
        for def in CURIO_DEFS {
            map.insert(dd_hash_i32(def.id), def);
        }
        map
    })
}

pub fn supply_hash_map() -> &'static HashMap<i32, (&'static str, &'static str)> {
    static CACHE: OnceLock<HashMap<i32, (&'static str, &'static str)>> = OnceLock::new();
    CACHE.get_or_init(|| {
        let items: &[(&str, &str)] = &[
            ("firewood", "木柴"),
            ("dog_treats", "狗粮"),
            ("shovel", "铁铲"),
            ("bandage", "绷带"),
            ("antivenom", "解毒剂"),
            ("medicinal_herbs", "药草"),
            ("skeleton_key", "万能钥匙"),
            ("holy_water", "圣水"),
            ("torch", "火把"),
            ("laudanum", "鸦片酊"),
            ("the_blood", "血酿"),
            ("the_cure", "解药"),
            ("snake_scale", "护体之鳞"),
            ("aegis_scale", "护体之鳞"),
            ("spice", "碎片尘埃"),
            ("rope", "绳索"),
            ("food", "食物"),
            ("provision", "食物"),
        ];
        items
            .iter()
            .map(|&(id, zh)| (dd_hash_i32(id), (id, zh)))
            .collect()
    })
}

// ============================================================================
// Tier 2: Built-in Chinese Fallback Dictionaries
// (Consulted only when official game XML is unavailable or lacks an entry;
//  missing keys return None so GameLocalization falls back to the raw English ID.)
// ============================================================================

pub fn fallback_curio_name(id: &str) -> Option<&'static str> {
    curio_tactic_by_id(id).map(|d| d.fallback_name_zh)
}

pub fn fallback_dungeon_name(id: &str) -> Option<&'static str> {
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

pub fn fallback_difficulty_name(diff: i32) -> Option<&'static str> {
    match diff {
        1 => Some("学徒（1级）"),
        3 => Some("精英（3级）"),
        5 => Some("冠军（5级）"),
        6 => Some("极暗（6级）"),
        _ => None,
    }
}

pub fn fallback_length_name(len: i32) -> Option<&'static str> {
    match len {
        1 => Some("小型"),
        2 => Some("中型"),
        3 => Some("大型"),
        4 => Some("精疲力竭"),
        5 => Some("史诗"),
        _ => None,
    }
}

pub fn fallback_quest_type_name(qtype: &str) -> Option<&'static str> {
    match qtype {
        "explore" => Some("探索 90% 房间"),
        "cleanse" => Some("清理全部房间战斗"),
        "gather" => Some("收集任务物品"),
        "activate" => Some("激活任务奇物"),
        "kill_boss" => Some("击杀区域 Boss"),
        "plot_quest" => Some("剧情远征"),
        _ => None,
    }
}

pub fn fallback_hero_class_name(cls: &str) -> Option<&'static str> {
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

pub fn fallback_supply_name(id: &str) -> Option<&'static str> {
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

pub fn fallback_loot_name(item_type: &str, item_id: &str) -> Option<&'static str> {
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

pub fn fallback_monster_name(id: &str) -> Option<&'static str> {
    match id {
        // Bosses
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
        // Common Ruins / Demo fallbacks (used only when official XML is unavailable)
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
        "snake_scale" | "aegis_scale" => "⛨",
        _ => "•",
    }
}
