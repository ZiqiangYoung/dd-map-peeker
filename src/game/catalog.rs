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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum OutcomeTone {
    Positive,
    Negative,
    Neutral,
}

#[derive(Debug, Clone, Copy)]
pub struct CurioOutcomeDef {
    pub text: &'static str,
    pub tone: OutcomeTone,
}

#[derive(Debug, Clone, Copy)]
pub struct CurioInteractionDef {
    /// Standard supply ID. A row with neither ID nor label is bare-handed.
    pub supply_id: Option<&'static str>,
    /// Display label for a quest item outside the standard supply inventory.
    pub trigger_label: Option<&'static str>,
    pub outcomes: &'static [CurioOutcomeDef],
}

#[derive(Debug, Clone, Copy)]
pub struct CurioDef {
    pub id: &'static str,
    pub fallback_name_zh: &'static str,
    pub interactions: &'static [CurioInteractionDef],
    pub note: Option<&'static str>,
    /// Standard supply reserved by the planner for a required quest interaction.
    pub quest_supply: Option<&'static str>,
    pub risk: CurioRisk,
}

const fn positive(text: &'static str) -> CurioOutcomeDef {
    CurioOutcomeDef {
        text,
        tone: OutcomeTone::Positive,
    }
}

const fn negative(text: &'static str) -> CurioOutcomeDef {
    CurioOutcomeDef {
        text,
        tone: OutcomeTone::Negative,
    }
}

const fn neutral(text: &'static str) -> CurioOutcomeDef {
    CurioOutcomeDef {
        text,
        tone: OutcomeTone::Neutral,
    }
}

const fn bare(outcomes: &'static [CurioOutcomeDef]) -> CurioInteractionDef {
    CurioInteractionDef {
        supply_id: None,
        trigger_label: None,
        outcomes,
    }
}

const fn supply(id: &'static str, outcomes: &'static [CurioOutcomeDef]) -> CurioInteractionDef {
    CurioInteractionDef {
        supply_id: Some(id),
        ..bare(outcomes)
    }
}

const fn quest_item(
    label: &'static str,
    outcomes: &'static [CurioOutcomeDef],
) -> CurioInteractionDef {
    CurioInteractionDef {
        trigger_label: Some(label),
        ..bare(outcomes)
    }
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

// Percentages use normalized result weights, including nested effect and disease
// rolls. Multiple loot tables in one result are drawn together.
pub const CURIO_DEFS: &[CurioDef] = &[
    // Universal
    CurioDef {
        id: "crate",
        fallback_name_zh: "木箱",
        interactions: &[bare(&[positive("75% 祖产×1"), neutral("25% 无")])],
        note: None,
        quest_supply: None,
        risk: CurioRisk::Safe,
    },
    CurioDef {
        id: "discarded_pack",
        fallback_name_zh: "丢弃的背包",
        interactions: &[bare(&[
            positive("60% 补给×1 + 金币/宝石×2 + 日志条目"),
            positive("20% 侦察"),
            neutral("20% 无"),
        ])],
        note: None,
        quest_supply: None,
        risk: CurioRisk::Safe,
    },
    CurioDef {
        id: "eldritch_altar",
        fallback_name_zh: "旧神祭坛",
        interactions: &[
            bare(&[
                negative("40% 压力+25"),
                positive("10% 移除随机负面特质"),
                neutral("50% 无"),
            ]),
            supply("holy_water", &[positive("100% 移除随机负面特质")]),
        ],
        note: None,
        quest_supply: None,
        risk: CurioRisk::Caution,
    },
    CurioDef {
        id: "heirloom_chest",
        fallback_name_zh: "传家宝箱",
        interactions: &[
            bare(&[
                positive("75% 祖产×2"),
                negative("12.5% 流血"),
                negative("12.5% 腐蚀"),
            ]),
            supply("skeleton_key", &[positive("100% 祖产×4")]),
            supply("antivenom", &[positive("100% 祖产×3")]),
        ],
        note: None,
        quest_supply: None,
        risk: CurioRisk::Safe,
    },
    CurioDef {
        id: "sack",
        fallback_name_zh: "麻袋",
        interactions: &[bare(&[positive("75% 金币×1"), neutral("25% 无")])],
        note: None,
        quest_supply: None,
        risk: CurioRisk::Safe,
    },
    CurioDef {
        id: "sconce",
        fallback_name_zh: "壁灯",
        interactions: &[bare(&[positive("100% 火把")])],
        note: None,
        quest_supply: None,
        risk: CurioRisk::Safe,
    },
    CurioDef {
        id: "shamblers_altar",
        fallback_name_zh: "“跛行者”祭坛",
        interactions: &[
            bare(&[neutral("100% 无")]),
            supply("torch", &[negative("100% 召唤跛行者")]),
        ],
        note: None,
        quest_supply: None,
        risk: CurioRisk::Danger,
    },
    CurioDef {
        id: "stack_of_books",
        fallback_name_zh: "书堆",
        interactions: &[
            bare(&[
                positive("22.2% 随机正面特质"),
                positive("16.7% 日志条目"),
                negative("22.2% 压力+25"),
                negative("11.1% 随机负面特质"),
                negative("11.1% 光照-25"),
                neutral("16.7% 无"),
            ]),
            supply("torch", &[negative("100% 压力+100")]),
        ],
        note: None,
        quest_supply: None,
        risk: CurioRisk::Caution,
    },
    CurioDef {
        id: "unlocked_strongbox",
        fallback_name_zh: "未上锁的保险箱",
        interactions: &[bare(&[positive("75% 任意战利品×2"), negative("25% 腐蚀")])],
        note: None,
        quest_supply: None,
        risk: CurioRisk::Caution,
    },
    CurioDef {
        id: "locked_strongbox",
        fallback_name_zh: "锁上的箱子",
        interactions: &[
            bare(&[
                positive("50% 任意战利品×2"),
                negative("25% 流血"),
                negative("25% 腐蚀"),
            ]),
            supply("skeleton_key", &[positive("100% 任意战利品×3")]),
            supply(
                "shovel",
                &[positive("66.7% 任意战利品×2"), neutral("33.3% 无")],
            ),
        ],
        note: None,
        quest_supply: None,
        risk: CurioRisk::Safe,
    },
    CurioDef {
        id: "secret_stash",
        fallback_name_zh: "古老的神器",
        interactions: &[
            bare(&[positive("100% 金币/宝石×3")]),
            supply("skeleton_key", &[positive("100% 收藏家饰品或困惑三角体×3")]),
        ],
        note: Some("仅出现在密室。"),
        quest_supply: None,
        risk: CurioRisk::Safe,
    },
    CurioDef {
        id: "ancestors_knapsack",
        fallback_name_zh: "祖先的背包",
        interactions: &[bare(&[positive("100% 先祖饰品×1 + 金币/宝石×5")])],
        note: None,
        quest_supply: None,
        risk: CurioRisk::Safe,
    },
    // Ruins
    CurioDef {
        id: "alchemy_table",
        fallback_name_zh: "炼金桌",
        interactions: &[
            bare(&[
                negative("50% 腐蚀"),
                positive("25% 金币/宝石×1"),
                neutral("25% 无"),
            ]),
            supply("medicinal_herbs", &[positive("100% 金币/宝石×2")]),
            supply("torch", &[positive("100% 光照达到100")]),
        ],
        note: None,
        quest_supply: None,
        risk: CurioRisk::Caution,
    },
    CurioDef {
        id: "altar_of_light",
        fallback_name_zh: "光明祭坛",
        interactions: &[
            bare(&[positive("100% 伤害+20%（扎营前生效）")]),
            supply("holy_water", &[positive("100% 伤害+30%（扎营前生效）")]),
        ],
        note: None,
        quest_supply: None,
        risk: CurioRisk::Safe,
    },
    CurioDef {
        id: "bookshelf",
        fallback_name_zh: "书架",
        interactions: &[bare(&[
            positive("20% 侦察"),
            negative("20% 压力+15"),
            positive("13.3% 随机正面特质"),
            negative("6.7% 随机负面特质"),
            positive("20% 日志条目"),
            neutral("20% 无"),
        ])],
        note: None,
        quest_supply: None,
        risk: CurioRisk::Caution,
    },
    CurioDef {
        id: "confession_booth",
        fallback_name_zh: "告解室",
        interactions: &[
            bare(&[
                negative("50% 压力+15"),
                positive("25% 金币/饰品×6 + 日志条目"),
                positive("25% 移除随机负面特质"),
            ]),
            supply("holy_water", &[positive("100% 压力-30")]),
        ],
        note: None,
        quest_supply: None,
        risk: CurioRisk::Caution,
    },
    CurioDef {
        id: "decorative_urn",
        fallback_name_zh: "装饰瓮",
        interactions: &[
            bare(&[
                positive("44.4% 宝石/饰品×1 + 宝石×2"),
                negative("22.2% 腐蚀"),
                negative("7.4% 疾病「渐进咳嗽」"),
                negative("3.7% 随机疾病"),
                neutral("22.2% 无"),
            ]),
            supply("holy_water", &[positive("100% 宝石/饰品×2 + 宝石×2")]),
            supply("shovel", &[negative("100% 负面特质「负罪感」")]),
        ],
        note: None,
        quest_supply: None,
        risk: CurioRisk::Caution,
    },
    CurioDef {
        id: "holy_fountain",
        fallback_name_zh: "圣泉",
        interactions: &[
            bare(&[
                positive("50% 压力-10、清除状态、治疗5"),
                positive("50% 金币/宝石×2"),
            ]),
            supply("holy_water", &[positive("100% 压力-20、清除状态、治疗12")]),
        ],
        note: None,
        quest_supply: None,
        risk: CurioRisk::Safe,
    },
    CurioDef {
        id: "iron_maiden",
        fallback_name_zh: "铁处女",
        interactions: &[
            bare(&[
                positive("40% 任意战利品×2"),
                negative("20% 负面特质「幽闭恐惧」"),
                negative("13.3% 疾病「破伤风」"),
                negative("6.7% 随机疾病"),
                neutral("20% 无"),
            ]),
            supply("medicinal_herbs", &[positive("100% 任意战利品×2")]),
        ],
        note: None,
        quest_supply: None,
        risk: CurioRisk::Caution,
    },
    CurioDef {
        id: "locked_display_cabinet",
        fallback_name_zh: "锁上的陈列柜",
        interactions: &[
            bare(&[negative("50% 流血"), negative("50% 腐蚀")]),
            supply(
                "skeleton_key",
                &[positive("100% 金币/祖产×3 + 金币/宝石×2")],
            ),
            supply("shovel", &[positive("100% 金币/祖产×2 + 金币/宝石×2")]),
        ],
        note: None,
        quest_supply: None,
        risk: CurioRisk::Safe,
    },
    CurioDef {
        id: "locked_sarcophagus",
        fallback_name_zh: "锁住的石棺",
        interactions: &[
            bare(&[negative("50% 流血"), negative("50% 腐蚀")]),
            supply(
                "skeleton_key",
                &[positive("100% 金币/祖产×2 + 金币/饰品×1")],
            ),
            supply("shovel", &[positive("100% 金币/祖产×1 + 金币/饰品×1")]),
        ],
        note: None,
        quest_supply: None,
        risk: CurioRisk::Safe,
    },
    CurioDef {
        id: "sarcophagus",
        fallback_name_zh: "石棺",
        interactions: &[bare(&[
            positive("60% 金币/祖产×2"),
            negative("20% 负面特质「死亡恐惧」"),
            neutral("20% 无"),
        ])],
        note: None,
        quest_supply: None,
        risk: CurioRisk::Caution,
    },
    CurioDef {
        id: "suit_of_armor",
        fallback_name_zh: "一套盔甲",
        interactions: &[bare(&[
            positive("75% 防御+15%、闪避+10（扎营前生效）"),
            positive("12.5% 正面特质「遗迹冒险者」"),
            positive("12.5% 正面特质「遗迹战术家」"),
        ])],
        note: None,
        quest_supply: None,
        risk: CurioRisk::Safe,
    },
    // Weald
    CurioDef {
        id: "ancient_coffin",
        fallback_name_zh: "古老的棺材",
        interactions: &[bare(&[
            positive("50% 金币/祖产×2"),
            positive("8.3% 正面特质「荒野冒险者」"),
            positive("8.3% 正面特质「荒野探索者」"),
            neutral("33.3% 无"),
        ])],
        note: None,
        quest_supply: None,
        risk: CurioRisk::Safe,
    },
    CurioDef {
        id: "beast_carcass",
        fallback_name_zh: "野兽尸骸",
        interactions: &[
            bare(&[
                positive("42.9% 食物×1"),
                negative("19% 随机疾病"),
                negative("9.5% 疾病「狂犬病」"),
                negative("14.3% 负面特质「动物恐惧」"),
                neutral("14.3% 无"),
            ]),
            supply("medicinal_herbs", &[positive("100% 食物×2")]),
        ],
        note: None,
        quest_supply: None,
        risk: CurioRisk::Caution,
    },
    CurioDef {
        id: "cosmic_spiderweb",
        fallback_name_zh: "诡异的蛛网",
        interactions: &[
            bare(&[
                positive("40% 金币/宝石×1 + 宝石/饰品×1"),
                negative("10% 负面特质「反应迟钝」"),
                negative("10% 负面特质「拔枪迟缓」"),
                neutral("40% 无"),
            ]),
            supply("bandage", &[positive("100% 金币/宝石×2 + 宝石/饰品×1")]),
        ],
        note: None,
        quest_supply: None,
        risk: CurioRisk::Caution,
    },
    CurioDef {
        id: "lost_luggage",
        fallback_name_zh: "被弃下的行李",
        interactions: &[
            bare(&[
                positive("50% 任意战利品×4 + 日志条目"),
                negative("50% 腐蚀"),
            ]),
            supply("skeleton_key", &[positive("100% 任意战利品×3")]),
            supply("antivenom", &[positive("100% 任意战利品×3")]),
        ],
        note: None,
        quest_supply: None,
        risk: CurioRisk::Safe,
    },
    CurioDef {
        id: "mummified_remains",
        fallback_name_zh: "木乃伊化的尸体",
        interactions: &[
            bare(&[
                positive("40% 金币/饰品×1"),
                negative("40% 腐蚀"),
                neutral("20% 无"),
            ]),
            supply("bandage", &[positive("100% 金币/饰品×2")]),
        ],
        note: None,
        quest_supply: None,
        risk: CurioRisk::Caution,
    },
    CurioDef {
        id: "old_tree",
        fallback_name_zh: "老树",
        interactions: &[
            bare(&[
                positive("50% 任意战利品×2"),
                negative("25% 腐蚀"),
                neutral("25% 无"),
            ]),
            supply("antivenom", &[positive("100% 任意战利品×3")]),
        ],
        note: None,
        quest_supply: None,
        risk: CurioRisk::Caution,
    },
    CurioDef {
        id: "pristine_fountain",
        fallback_name_zh: "未被污染的喷泉",
        interactions: &[
            bare(&[positive("100% 压力-20")]),
            supply("holy_water", &[positive("100% 压力-30")]),
        ],
        note: None,
        quest_supply: None,
        risk: CurioRisk::Safe,
    },
    CurioDef {
        id: "shallow_grave",
        fallback_name_zh: "浅浅的坟墓",
        interactions: &[
            bare(&[negative("50% 腐蚀"), negative("50% 随机疾病")]),
            supply("shovel", &[positive("100% 宝石/祖产×3")]),
        ],
        note: None,
        quest_supply: None,
        risk: CurioRisk::Caution,
    },
    CurioDef {
        id: "travellers_tent",
        fallback_name_zh: "旅行者的帐篷",
        interactions: &[bare(&[
            positive("37.5% 金币/补给×4 + 金币/祖产×4 + 日志条目"),
            positive("37.5% 侦察"),
            negative("12.5% 压力+25"),
            neutral("12.5% 无"),
        ])],
        note: None,
        quest_supply: None,
        risk: CurioRisk::Caution,
    },
    CurioDef {
        id: "troubling_effigy",
        fallback_name_zh: "令人不安的模像",
        interactions: &[
            bare(&[
                positive("18.8% 随机正面特质"),
                negative("18.8% 随机负面特质"),
                negative("18.8% 流血"),
                negative("9.4% 腐蚀"),
                negative("9.4% 压力+15"),
                neutral("25% 无"),
            ]),
            supply("holy_water", &[positive("100% 随机正面特质")]),
        ],
        note: None,
        quest_supply: None,
        risk: CurioRisk::Caution,
    },
    // Warrens
    CurioDef {
        id: "skull_altar",
        fallback_name_zh: "骨之祭坛",
        interactions: &[bare(&[positive(
            "100% 伤害+15%、精准+10、暴击+5%、清除状态（扎营前生效）",
        )])],
        note: None,
        quest_supply: None,
        risk: CurioRisk::Safe,
    },
    CurioDef {
        id: "dinner_cart",
        fallback_name_zh: "“餐车”",
        interactions: &[
            bare(&[
                positive("37.5% 食物×1 + 金币/饰品×1"),
                negative("25% 腐蚀"),
                negative("12.5% 疾病「黑死病」"),
                neutral("25% 无"),
            ]),
            supply("medicinal_herbs", &[positive("100% 食物×3 + 金币/饰品×1")]),
        ],
        note: None,
        quest_supply: None,
        risk: CurioRisk::Caution,
    },
    CurioDef {
        id: "makeshift_dining_table",
        fallback_name_zh: "拼凑的餐桌",
        interactions: &[
            bare(&[
                positive("25% 食物×1 + 金币/补给×1"),
                negative("25% 腐蚀"),
                negative("25% 疾病「绦虫」"),
                neutral("25% 无"),
            ]),
            supply("medicinal_herbs", &[positive("100% 食物×2 + 金币/补给×1")]),
        ],
        note: None,
        quest_supply: None,
        risk: CurioRisk::Caution,
    },
    CurioDef {
        id: "moonshine_barrel",
        fallback_name_zh: "私酿酒桶",
        interactions: &[
            bare(&[
                positive("33.3% 食物×1 + 金币/补给×1"),
                negative("33.3% 腐蚀"),
                negative("11.1% 负面特质「酒鬼」"),
                neutral("22.2% 无"),
            ]),
            supply(
                "medicinal_herbs",
                &[positive("100% 伤害+30%（扎营前生效）")],
            ),
        ],
        note: None,
        quest_supply: None,
        risk: CurioRisk::Caution,
    },
    CurioDef {
        id: "occult_scrawlings",
        fallback_name_zh: "神秘涂画",
        interactions: &[
            bare(&[
                positive("33.3% 随机正面特质"),
                negative("16.7% 随机负面特质"),
                negative("25% 压力+25"),
                neutral("25% 无"),
            ]),
            supply("holy_water", &[negative("100% 闪避-20（扎营前生效）")]),
        ],
        note: None,
        quest_supply: None,
        risk: CurioRisk::Caution,
    },
    CurioDef {
        id: "pile_of_bones",
        fallback_name_zh: "骸骨堆",
        interactions: &[
            bare(&[
                positive("25% 任意战利品×2"),
                negative("25% 负面特质「嗜血」"),
                negative("25% 随机疾病"),
                neutral("25% 无"),
            ]),
            supply("holy_water", &[positive("100% 任意战利品×2")]),
        ],
        note: None,
        quest_supply: None,
        risk: CurioRisk::Caution,
    },
    CurioDef {
        id: "pile_of_scrolls",
        fallback_name_zh: "一堆卷轴",
        interactions: &[
            bare(&[
                positive("28.6% 侦察"),
                negative("14.3% 压力+15"),
                positive("14.3% 日志条目"),
                positive("9.5% 随机正面特质"),
                negative("4.8% 随机负面特质"),
                neutral("28.6% 无"),
            ]),
            supply("torch", &[positive("100% 移除随机负面特质")]),
        ],
        note: None,
        quest_supply: None,
        risk: CurioRisk::Safe,
    },
    CurioDef {
        id: "knife_rack",
        fallback_name_zh: "刀架",
        interactions: &[
            bare(&[
                positive("40% 金币/宝石×1 + 食物×1"),
                negative("40% 流血"),
                neutral("20% 无"),
            ]),
            supply("bandage", &[positive("100% 金币/宝石×2 + 食物×1")]),
        ],
        note: None,
        quest_supply: None,
        risk: CurioRisk::Caution,
    },
    CurioDef {
        id: "sacrificial_stone",
        fallback_name_zh: "献祭石碑",
        interactions: &[bare(&[
            negative("50% 压力+50"),
            positive("25% 移除随机负面特质"),
            positive("12.5% 正面特质「兽窟探索者」"),
            positive("12.5% 正面特质「兽窟拾荒者」"),
        ])],
        note: None,
        quest_supply: None,
        risk: CurioRisk::Danger,
    },
    // Cove
    CurioDef {
        id: "barnacle_crusted_chest",
        fallback_name_zh: "藤壶覆盖的箱子",
        interactions: &[
            bare(&[
                positive("50% 任意战利品×2"),
                negative("25% 流血"),
                neutral("25% 无"),
            ]),
            supply("shovel", &[positive("100% 任意战利品×3")]),
        ],
        note: None,
        quest_supply: None,
        risk: CurioRisk::Caution,
    },
    CurioDef {
        id: "bas_relief",
        fallback_name_zh: "浮雕",
        interactions: &[
            bare(&[
                positive("66.7% 随机正面特质"),
                negative("33.3% 随机负面特质"),
            ]),
            supply("shovel", &[negative("100% 压力+100")]),
        ],
        note: None,
        quest_supply: None,
        risk: CurioRisk::Caution,
    },
    CurioDef {
        id: "eerie_coral",
        fallback_name_zh: "怪诞的珊瑚",
        interactions: &[
            bare(&[
                positive("50% 压力-10"),
                negative("25% 压力+25"),
                neutral("25% 无"),
            ]),
            supply("medicinal_herbs", &[positive("100% 移除随机负面特质")]),
        ],
        note: None,
        quest_supply: None,
        risk: CurioRisk::Safe,
    },
    CurioDef {
        id: "fish_idol",
        fallback_name_zh: "鱼面神像",
        interactions: &[
            bare(&[
                negative("50% 伤害-25%、精准-10（扎营前生效）"),
                negative("50% 闪避-12（扎营前生效）"),
            ]),
            supply("holy_water", &[positive("100% 伤害+18%（扎营前生效）")]),
        ],
        note: None,
        quest_supply: None,
        risk: CurioRisk::Caution,
    },
    CurioDef {
        id: "giant_fish_carcass",
        fallback_name_zh: "鱼类尸骸",
        interactions: &[
            bare(&[
                positive("16.7% 宝石/饰品×1 + 金币/宝石×1 + 补给×1"),
                negative("16.7% 疾病「红疫」"),
                negative("11.1% 流血"),
                negative("5.6% 腐蚀"),
                neutral("50% 无"),
            ]),
            supply(
                "medicinal_herbs",
                &[positive("100% 宝石/饰品×2 + 金币/宝石×1 + 补给×2")],
            ),
        ],
        note: None,
        quest_supply: None,
        risk: CurioRisk::Caution,
    },
    CurioDef {
        id: "giant_oyster",
        fallback_name_zh: "巨型砗磲",
        interactions: &[
            bare(&[
                positive("40% 金币/饰品×2"),
                negative("40% 流血"),
                neutral("20% 无"),
            ]),
            supply("shovel", &[positive("100% 金币/饰品×3")]),
            supply("dog_treats", &[positive("100% 闪避+25（扎营前生效）")]),
        ],
        note: None,
        quest_supply: None,
        risk: CurioRisk::Caution,
    },
    CurioDef {
        id: "ships_figurehead",
        fallback_name_zh: "艏饰像",
        interactions: &[bare(&[
            positive("66.7% 压力-30"),
            positive("33.3% 伤害+20%、速度+4（扎营前生效）"),
        ])],
        note: None,
        quest_supply: None,
        risk: CurioRisk::Safe,
    },
    CurioDef {
        id: "brackish_tidepool",
        fallback_name_zh: "黑色的潮水潭",
        interactions: &[
            bare(&[
                positive("75% 腐蚀/流血/疾病/减益抗性+33%（扎营前生效）"),
                negative("25% 随机疾病"),
            ]),
            supply(
                "antivenom",
                &[positive("50% 治疗5"), positive("50% 压力-6")],
            ),
        ],
        note: None,
        quest_supply: None,
        risk: CurioRisk::Caution,
    },
    // Courtyard (Crimson Court)
    CurioDef {
        id: "cc_bloodflower",
        fallback_name_zh: "血之花",
        interactions: &[
            bare(&[
                negative("38.5% 压力+15"),
                positive("23.1% 侦察"),
                positive("15.4% 任意战利品×2 + 低概率血酿"),
                negative("3.8% 猩红诅咒"),
                negative("2.6% 疾病「破伤风」"),
                negative("1.3% 随机疾病"),
                neutral("15.4% 无"),
            ]),
            supply("shovel", &[positive("100% 祖产×2 + 任意战利品×1")]),
            supply("holy_water", &[negative("100% 压力+15")]),
            supply("the_blood", &[neutral("100% 无（花朵生长）")]),
        ],
        note: None,
        quest_supply: None,
        risk: CurioRisk::Caution,
    },
    CurioDef {
        id: "cc_damned_fountain",
        fallback_name_zh: "可憎的喷泉",
        interactions: &[
            bare(&[
                negative("60% 流血"),
                negative("20% 猩红诅咒"),
                positive("20% 任意战利品×2 + 低概率血酿"),
            ]),
            supply("holy_water", &[positive("100% 压力-30")]),
            supply("torch", &[negative("100% 压力+10")]),
        ],
        note: None,
        quest_supply: None,
        risk: CurioRisk::Caution,
    },
    CurioDef {
        id: "cc_wine_crate",
        fallback_name_zh: "酒箱",
        interactions: &[
            bare(&[
                positive("41.7% 血酿（每次25%）×2 + 任意战利品×1 + 金币/补给×4"),
                negative("16.7% 猩红诅咒"),
                negative("16.7% 负面特质「酒鬼」"),
                positive("8.3% 侦察"),
                negative("8.3% 流血"),
                neutral("8.3% 无"),
            ]),
            supply("shovel", &[positive("100% 木柴")]),
            supply("antivenom", &[positive("100% 压力-30")]),
        ],
        note: None,
        quest_supply: None,
        risk: CurioRisk::Safe,
    },
    CurioDef {
        id: "cc_hive",
        fallback_name_zh: "害虫密布的虫巢",
        interactions: &[
            bare(&[
                positive("75% 任意战利品×2 + 低概率血酿"),
                negative("25% 流血"),
            ]),
            supply("torch", &[positive("100% 任意战利品×3 + 低概率血酿")]),
        ],
        note: None,
        quest_supply: None,
        risk: CurioRisk::Caution,
    },
    CurioDef {
        id: "cc_bone_pile",
        fallback_name_zh: "诡异骨堆",
        interactions: &[
            bare(&[
                negative("50% 流血"),
                positive("20% 任意战利品×2 + 低概率血酿"),
                negative("10% 猩红诅咒"),
                neutral("20% 无"),
            ]),
            supply("bandage", &[positive("100% 任意战利品×1 + 低概率血酿")]),
            supply("the_blood", &[negative("100% 召唤乞血者、谄媚者与绅士")]),
        ],
        note: None,
        quest_supply: None,
        risk: CurioRisk::Caution,
    },
    CurioDef {
        id: "cc_egg_cluster",
        fallback_name_zh: "悸动的虫茧",
        interactions: &[
            bare(&[
                negative("75% 召唤乞血者、谄媚者与绅士"),
                positive("12.5% 任意战利品×3 + 低概率血酿"),
                neutral("12.5% 无"),
            ]),
            supply("torch", &[positive("100% 压力-30")]),
        ],
        note: None,
        quest_supply: None,
        risk: CurioRisk::Caution,
    },
    CurioDef {
        id: "cc_infested_egg_cluster",
        fallback_name_zh: "悸动的虫茧（感染）",
        interactions: &[bare(&[negative("100% 召唤守门人及其随从")])],
        note: Some("仅在高感染度时出现。"),
        quest_supply: None,
        risk: CurioRisk::Caution,
    },
    CurioDef {
        id: "cc_food_cart",
        fallback_name_zh: "被遗忘的佳肴",
        interactions: &[
            bare(&[
                positive("20% 金币/补给×4 + 补给×1 + 血酿（16.7%）"),
                negative("20% 负面特质「压力食客」"),
                negative("20% 腐蚀"),
                negative("13.3% 猩红诅咒"),
                negative("6.7% 随机疾病"),
                neutral("20% 无"),
            ]),
            supply("medicinal_herbs", &[positive("100% 食物×2 + 金币/补给×1")]),
        ],
        note: None,
        quest_supply: None,
        risk: CurioRisk::Caution,
    },
    CurioDef {
        id: "cc_hammer_game",
        fallback_name_zh: "令人不安的消遣之物",
        interactions: &[
            bare(&[
                negative("40% 压力+25"),
                positive("15% 随机正面特质"),
                negative("15% 随机负面特质"),
                positive("10% 任意战利品×2 + 低概率血酿×2"),
                neutral("20% 无"),
            ]),
            supply("shovel", &[positive("100% 祖产×3")]),
        ],
        note: None,
        quest_supply: None,
        risk: CurioRisk::Caution,
    },
    CurioDef {
        id: "cc_shrew_elder",
        fallback_name_zh: "干瘦的被逐女",
        interactions: &[
            bare(&[
                positive("33.3% 侦察"),
                positive("33.3% 对异魔伤害+20%"),
                negative("8.3% 猩红诅咒"),
                negative("8.3% 随机疾病"),
                neutral("16.7% 无"),
            ]),
            supply("the_blood", &[positive("100% 非套装饰品×3")]),
        ],
        note: None,
        quest_supply: None,
        risk: CurioRisk::Caution,
    },
    CurioDef {
        id: "cc_shrew_hooded",
        fallback_name_zh: "遮掩的被逐者",
        interactions: &[
            bare(&[
                negative("42.9% 压力+15"),
                positive("28.6% 任意战利品×2 + 低概率血酿"),
                negative("9.5% 猩红诅咒"),
                negative("4.8% 随机疾病"),
                neutral("14.3% 无"),
            ]),
            supply("the_blood", &[positive("100% 非套装饰品×2")]),
        ],
        note: None,
        quest_supply: None,
        risk: CurioRisk::Caution,
    },
    CurioDef {
        id: "cc_treasure_chest",
        fallback_name_zh: "遗失的宝箱",
        interactions: &[
            bare(&[positive("100% 任意战利品×1 + 非套装饰品×2 + 宝石×1")]),
            supply("skeleton_key", &[positive("100% 祖产×2 + 任意战利品×1")]),
        ],
        note: None,
        quest_supply: None,
        risk: CurioRisk::Safe,
    },
    CurioDef {
        id: "trinket_chest",
        fallback_name_zh: "被遗忘的箱匣",
        interactions: &[
            bare(&[positive("100% 套装饰品×1")]),
            supply("skeleton_key", &[positive("100% 祖产×2 + 任意战利品×1")]),
        ],
        note: Some("仅出现在庭院主线任务。"),
        quest_supply: None,
        risk: CurioRisk::Safe,
    },
    // Quest curios (official prop IDs)
    CurioDef {
        id: "reliquary",
        fallback_name_zh: "圣物匣",
        interactions: &[bare(&[positive("100% 神圣遗物")])],
        note: None,
        quest_supply: None,
        risk: CurioRisk::Quest,
    },
    CurioDef {
        id: "foodstuff_crate",
        fallback_name_zh: "存食物的板条箱",
        interactions: &[bare(&[positive("100% 谷物袋")])],
        note: None,
        quest_supply: None,
        risk: CurioRisk::Quest,
    },
    CurioDef {
        id: "shipment_crates",
        fallback_name_zh: "先祖收集的文物",
        interactions: &[bare(&[positive("100% 先祖遗物")])],
        note: None,
        quest_supply: None,
        risk: CurioRisk::Quest,
    },
    CurioDef {
        id: "chirurgeons_satchel",
        fallback_name_zh: "医生的手提包",
        interactions: &[bare(&[positive("100% 强效药剂")])],
        note: None,
        quest_supply: None,
        risk: CurioRisk::Quest,
    },
    CurioDef {
        id: "infected_corpse",
        fallback_name_zh: "被感染的尸体",
        interactions: &[quest_item("强效药膏", &[positive("100% 净化尸体")])],
        note: None,
        quest_supply: None,
        risk: CurioRisk::Quest,
    },
    CurioDef {
        id: "corrupted_altar",
        fallback_name_zh: "被腐化的祭坛",
        interactions: &[quest_item("祝圣精华", &[positive("100% 净化祭坛")])],
        note: None,
        quest_supply: None,
        risk: CurioRisk::Quest,
    },
    CurioDef {
        id: "protective_ward",
        fallback_name_zh: "守护石",
        interactions: &[quest_item("松果腺", &[positive("100% 点亮结界")])],
        note: None,
        quest_supply: None,
        risk: CurioRisk::Quest,
    },
    CurioDef {
        id: "animalistic_shrine",
        fallback_name_zh: "兽性神龛",
        interactions: &[quest_item("镐", &[positive("100% 摧毁神龛")])],
        note: None,
        quest_supply: None,
        risk: CurioRisk::Quest,
    },
    CurioDef {
        id: "cc_wine_crate_quest",
        fallback_name_zh: "“酿酒师储备”",
        interactions: &[bare(&[positive("100% 血酿×3~5")])],
        note: Some("仅出现在「收集血酿」任务。"),
        quest_supply: None,
        risk: CurioRisk::Quest,
    },
    CurioDef {
        id: "cc_hive_quest",
        fallback_name_zh: "害虫密布的虫巢",
        interactions: &[supply("torch", &[positive("100% 焚烧虫巢")])],
        note: None,
        quest_supply: Some("torch"),
        risk: CurioRisk::Quest,
    },
    CurioDef {
        id: "beacon",
        fallback_name_zh: "铁王冠",
        interactions: &[quest_item("赞颂之手", &[positive("100% 点亮铁王冠")])],
        note: None,
        quest_supply: None,
        risk: CurioRisk::Quest,
    },
    CurioDef {
        id: "goal_strongbox",
        fallback_name_zh: "大保险箱",
        interactions: &[bare(&[positive("100% 金币/宝石×3 + 饰品×1")])],
        note: None,
        quest_supply: None,
        risk: CurioRisk::Quest,
    },
    // Legacy quest IDs kept for backwards compatibility
    CurioDef {
        id: "holy_relic",
        fallback_name_zh: "神圣的遗物",
        interactions: &[bare(&[positive("100% 神圣遗物")])],
        note: None,
        quest_supply: None,
        risk: CurioRisk::Quest,
    },
    CurioDef {
        id: "grain_sack",
        fallback_name_zh: "谷物袋",
        interactions: &[bare(&[positive("100% 谷物袋")])],
        note: None,
        quest_supply: None,
        risk: CurioRisk::Quest,
    },
    CurioDef {
        id: "ancient_relic",
        fallback_name_zh: "先祖的遗物",
        interactions: &[bare(&[positive("100% 先祖遗物")])],
        note: None,
        quest_supply: None,
        risk: CurioRisk::Quest,
    },
    CurioDef {
        id: "medicine_crate",
        fallback_name_zh: "药物箱",
        interactions: &[bare(&[positive("100% 药物")])],
        note: None,
        quest_supply: None,
        risk: CurioRisk::Quest,
    },
    CurioDef {
        id: "pickaxe_crate",
        fallback_name_zh: "鹤嘴锄箱",
        interactions: &[bare(&[positive("100% 鹤嘴锄")])],
        note: None,
        quest_supply: None,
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
        "kill_boss" | "kill_statue" | "kill_miller" | "kill_sleeper" => Some("击杀区域 Boss"),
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
