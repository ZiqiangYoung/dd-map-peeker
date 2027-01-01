//! Expected optional loot per interaction. Build once per expedition, before
//! allocating supplies. Only the tests need to interpret catalog display text.

use std::collections::HashMap;
use std::ops::{Add, Mul};

use crate::game::catalog::canonical_curio_id;
use crate::game::model::TileContent;

/// The factor of three keeps the strongbox's 2/3 success probability exact.
pub(super) const SCALE: i64 = 3_000_000;

/// Field order defines the objective. Even one fixed-point unit of heirlooms
/// takes precedence over any amount of wealth.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct LootValue {
    /// Expected individual heirlooms, in units of 1/SCALE.
    pub(super) heirloom: i64,
    /// Expected gold/gem piles or their equivalent, in units of 1/SCALE.
    pub(super) wealth: i64,
}

impl Add for LootValue {
    type Output = Self;

    fn add(self, other: Self) -> Self {
        Self {
            heirloom: self.heirloom + other.heirloom,
            wealth: self.wealth + other.wealth,
        }
    }
}

impl Mul<i64> for LootValue {
    type Output = Self;

    fn mul(self, count: i64) -> Self {
        Self {
            heirloom: self.heirloom * count,
            wealth: self.wealth * count,
        }
    }
}

impl LootValue {
    fn fraction(self, numerator: i64, denominator: i64) -> Self {
        let total = self * numerator;
        debug_assert_eq!(total.heirloom % denominator, 0);
        debug_assert_eq!(total.wealth % denominator, 0);
        Self {
            heirloom: total.heirloom / denominator,
            wealth: total.wealth / denominator,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct LootOption {
    pub(super) supply: Option<&'static str>,
    pub(super) value: LootValue,
}

pub(super) struct LootTable {
    by_id: HashMap<&'static str, Vec<LootOption>>,
}

// Estimated pieces per heirloom roll, in quarters. Model smaller portrait
// bundles in the Warrens, larger crest bundles in the Cove, and intermediate
// bust/deed bundles elsewhere. Unknown regions use the middle row.
// Columns are apprentice, veteran and champion (including higher levels).
fn heirloom_roll(dungeon_id: &str, difficulty: i32) -> LootValue {
    let quarters = match dungeon_id {
        "warrens" => [5, 6, 7],
        "cove" => [8, 9, 10],
        _ => [6, 7, 8],
    };
    let tier = match difficulty {
        ..=2 => 0,
        3..=4 => 1,
        _ => 2,
    };
    LootValue {
        heirloom: quarters[tier] * SCALE / 4,
        wealth: 0,
    }
}

pub(super) fn crimson_court<'a>(
    dungeon_id: &str,
    blood: i32,
    mut curio_ids: impl Iterator<Item = &'a str>,
) -> bool {
    dungeon_id == "courtyard"
        || blood > 0
        || curio_ids.any(|id| canonical_curio_id(id).starts_with("cc_"))
}

impl LootTable {
    pub(super) fn new(dungeon_id: &str, difficulty: i32, crimson_court: bool) -> Self {
        // CURIO_DEFS specifies roll counts and success chances. The weights
        // within a roll are baseline estimates. One gold or gem roll is one
        // pile. Ordinary trinkets, supplies and other incidental drops score 0.
        let heirloom = heirloom_roll(dungeon_id, difficulty);
        let pile = LootValue {
            heirloom: 0,
            wealth: SCALE,
        };
        let gold_or_heirloom = (pile + heirloom).fraction(1, 2);
        let gem_or_heirloom = gold_or_heirloom;
        let gold_or_trinket = pile.fraction(3, 4);
        let gem_or_trinket = gold_or_trinket;
        let gold_or_supply = pile.fraction(1, 2);
        // Any loot: one heirloom, two wealth and one unscored share.
        // Allow one extra unscored share for the expanded Crimson Court pool.
        let any = (heirloom + pile * 2).fraction(1, if crimson_court { 5 } else { 4 });
        // One premium secret-room roll is valued at four ordinary piles.
        let collector_or_trapezohedron = pile * 4;

        // Explicit allowlist per interaction. The caller handles availability
        // and consumption, so equivalent options with different costs survive.
        let mut by_id = HashMap::new();
        let mut add = |id, supply, value| {
            by_id
                .entry(id)
                .or_insert_with(Vec::new)
                .push(LootOption { supply, value });
        };
        let key = Some("skeleton_key");
        let shovel = Some("shovel");
        let herbs = Some("medicinal_herbs");
        let antivenom = Some("antivenom");
        let bandage = Some("bandage");
        let holy_water = Some("holy_water");

        // Universal
        add("crate", None, heirloom.fraction(3, 4));
        add("discarded_pack", None, (pile * 2).fraction(3, 5));
        add("heirloom_chest", key, heirloom * 4);
        add("heirloom_chest", antivenom, heirloom * 3);
        add("sack", None, pile.fraction(3, 4));
        add("locked_strongbox", key, any * 3);
        add("locked_strongbox", shovel, (any * 2).fraction(2, 3));
        add("secret_stash", None, pile * 3);
        add("secret_stash", key, collector_or_trapezohedron * 3);
        add("ancestors_knapsack", None, pile * 5);

        // Ruins
        add("alchemy_table", herbs, pile * 2);
        add("decorative_urn", holy_water, gem_or_trinket * 2 + pile * 2);
        add("holy_fountain", None, (pile * 2).fraction(1, 2));
        add("iron_maiden", herbs, any * 2);
        add(
            "locked_display_cabinet",
            key,
            gold_or_heirloom * 3 + pile * 2,
        );
        add(
            "locked_display_cabinet",
            shovel,
            gold_or_heirloom * 2 + pile * 2,
        );
        add(
            "locked_sarcophagus",
            key,
            gold_or_heirloom * 2 + gold_or_trinket,
        );
        add(
            "locked_sarcophagus",
            shovel,
            gold_or_heirloom + gold_or_trinket,
        );

        // Weald
        add("cosmic_spiderweb", bandage, pile * 2 + gem_or_trinket);
        add("lost_luggage", key, any * 3);
        add("lost_luggage", antivenom, any * 3);
        add("mummified_remains", bandage, gold_or_trinket * 2);
        add("old_tree", antivenom, any * 3);
        add("shallow_grave", shovel, gem_or_heirloom * 3);

        // Warrens
        add("dinner_cart", herbs, gold_or_trinket);
        add("makeshift_dining_table", herbs, gold_or_supply);
        add("pile_of_bones", holy_water, any * 2);
        add("knife_rack", bandage, pile * 2);

        // Cove
        add("barnacle_crusted_chest", shovel, any * 3);
        add("giant_fish_carcass", herbs, gem_or_trinket * 2 + pile);
        add("giant_oyster", shovel, gold_or_trinket * 3);

        // Courtyard
        add("cc_bloodflower", shovel, heirloom * 2 + any);
        add("cc_hive", Some("torch"), any * 3);
        add("cc_bone_pile", bandage, any);
        add("cc_food_cart", herbs, gold_or_supply);
        add("cc_hammer_game", shovel, heirloom * 3);
        add("cc_treasure_chest", None, any + pile);
        add("cc_treasure_chest", key, heirloom * 2 + any);
        add("trinket_chest", key, heirloom * 2 + any);

        Self { by_id }
    }

    /// Returns all safe, profitable interactions, regardless of current stock.
    pub(super) fn tile_options(
        &self,
        content: TileContent,
        curio_id: Option<&str>,
        is_quest: bool,
    ) -> &[LootOption] {
        if content.is_quest_content() || is_quest {
            return &[];
        }
        let id = match curio_id {
            None | Some("") if content == TileContent::SecretTreasure => "secret_stash",
            Some(id) => canonical_curio_id(id),
            None => return &[],
        };
        self.by_id.get(id).map_or(&[], Vec::as_slice)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::catalog::{CURIO_DEFS, CurioRisk, OutcomeTone, supply_hash_map};

    fn table(dungeon: &str, difficulty: i32, blood: i32, marker: Option<&str>) -> LootTable {
        LootTable::new(
            dungeon,
            difficulty,
            crimson_court(dungeon, blood, marker.into_iter()),
        )
    }

    impl LootTable {
        fn options(&self, id: &str) -> &[LootOption] {
            self.tile_options(TileContent::Curio, Some(id), false)
        }
    }

    #[test]
    fn every_option_matches_a_safe_catalog_interaction() {
        let loot = table("crypts", 1, 0, None);
        for (&id, options) in &loot.by_id {
            let def = CURIO_DEFS
                .iter()
                .find(|def| def.id == id)
                .unwrap_or_else(|| panic!("unknown curio {id}"));
            assert_ne!(def.risk, CurioRisk::Quest, "{id}");
            assert_eq!(loot.options(id), options);
            for option in options {
                let supply = option.supply;
                if let Some(item) = supply {
                    assert!(
                        supply_hash_map().values().any(|&(name, _)| name == item),
                        "{item}"
                    );
                }
                let row = def
                    .interactions
                    .iter()
                    .find(|row| row.trigger_label.is_none() && row.supply_id == supply)
                    .unwrap_or_else(|| panic!("unknown interaction {id} {supply:?}"));
                for outcome in row.outcomes {
                    assert_ne!(outcome.tone, OutcomeTone::Negative, "{id} {supply:?}");
                    assert!(!outcome.text.contains("特质"), "{id} {supply:?}");
                }
                assert!(option.value > LootValue::default(), "{id} {supply:?}");
            }
        }
    }

    #[test]
    fn includes_each_eligible_catalog_interaction_exactly_once() {
        let loot = table("courtyard", 5, 0, None);
        for def in CURIO_DEFS {
            let options = loot.options(def.id);
            for row in def.interactions {
                let safe = row.outcomes.iter().all(|outcome| {
                    outcome.tone != OutcomeTone::Negative && !outcome.text.contains("特质")
                });
                let pays = row.outcomes.iter().any(|outcome| {
                    ["祖产", "金币", "宝石", "任意战利品", "困惑三角体"]
                        .iter()
                        .any(|word| outcome.text.contains(word))
                });
                let eligible =
                    def.risk != CurioRisk::Quest && row.trigger_label.is_none() && safe && pays;
                let count = options.iter().filter(|o| o.supply == row.supply_id).count();
                assert_eq!(
                    count,
                    usize::from(eligible),
                    "{} {:?}",
                    def.id,
                    row.supply_id
                );
            }
        }
    }

    #[test]
    fn excludes_positive_quirks_and_unscored_rewards() {
        let loot = table("weald", 3, 0, None);
        for id in [
            "ancient_coffin",
            "suit_of_armor",
            "troubling_effigy",
            "eldritch_altar",
            "beast_carcass",
            "sconce",
            "pristine_fountain",
            "cc_wine_crate",
            "cc_shrew_elder",
            "goal_strongbox",
        ] {
            assert!(loot.options(id).is_empty(), "{id}");
        }
    }

    #[test]
    fn keeps_alternative_supplies_and_ranks_by_expected_drops() {
        let loot = table("crypts", 3, 0, None);
        for (id, alternative) in [
            ("heirloom_chest", Some("antivenom")),
            ("locked_display_cabinet", Some("shovel")),
            ("locked_sarcophagus", Some("shovel")),
            ("locked_strongbox", Some("shovel")),
            ("lost_luggage", Some("antivenom")),
            ("secret_stash", None),
            ("cc_treasure_chest", None),
        ] {
            let options = loot.options(id);
            assert_eq!(options.len(), 2, "{id}");
            let value = |supply| options.iter().find(|o| o.supply == supply).unwrap().value;
            let key = value(Some("skeleton_key"));
            let other = value(alternative);
            match id {
                "lost_luggage" => assert_eq!(key, other),
                "secret_stash" => {
                    assert_eq!((key.heirloom, other.heirloom), (0, 0));
                    assert!(key.wealth > other.wealth);
                    assert_eq!(other.wealth, 3 * SCALE);
                }
                _ => assert!(key > other, "{id}"),
            }
        }
    }

    #[test]
    fn heirloom_priority_is_absolute_and_wealth_breaks_ties() {
        let rich = LootValue {
            heirloom: 0,
            wealth: i64::MAX,
        };
        let tiny = LootValue {
            heirloom: 1,
            wealth: 0,
        };
        assert!(tiny > rich);
        assert!(tiny + rich > tiny);
    }

    #[test]
    fn weights_neutral_and_incidental_outcomes_without_rounding() {
        let loot = table("crypts", 1, 0, None);
        let bare = |id| loot.options(id)[0].value;
        assert_eq!(bare("crate").heirloom, 9 * SCALE / 8);
        assert_eq!(bare("sack").wealth, 3 * SCALE / 4);
        assert_eq!(bare("discarded_pack").wealth, 6 * SCALE / 5);
        assert_eq!(bare("holy_fountain").wealth, SCALE);
        let strongbox = loot.options("locked_strongbox");
        let shovel = strongbox
            .iter()
            .find(|o| o.supply == Some("shovel"))
            .unwrap();
        assert_eq!(shovel.value.heirloom, SCALE / 2);
        assert_eq!(shovel.value.wealth, 2 * SCALE / 3);
    }

    #[test]
    fn quest_flags_override_curios_and_secret_fallback() {
        let loot = table("crypts", 1, 0, None);
        for content in [TileContent::QuestRoom, TileContent::BattleAndQuestCurio] {
            assert!(loot.tile_options(content, Some("crate"), false).is_empty());
        }
        let secret = |id, quest| loot.tile_options(TileContent::SecretTreasure, id, quest);
        assert_eq!(secret(Some("crate"), false), loot.options("crate"));
        assert!(secret(Some("unknown"), false).is_empty());
        assert_eq!(secret(None, false), loot.options("secret_stash"));
        assert_eq!(secret(Some(""), false), loot.options("secret_stash"));
        assert!(secret(Some(""), true).is_empty());
        assert!(secret(Some("secret_stash"), true).is_empty());
    }

    #[test]
    fn region_difficulty_and_crimson_court_signals_select_roll_weights() {
        let base = table("crypts", 1, 0, None);
        assert_eq!(base.options("rack_of_blades"), base.options("knife_rack"));
        let chest = |loot: &LootTable| loot.options("heirloom_chest")[0].value;
        assert!(chest(&table("warrens", 1, 0, None)) < chest(&base));
        assert!(chest(&table("cove", 1, 0, None)) > chest(&base));
        assert!(chest(&table("crypts", 3, 0, None)) > chest(&base));
        let mixed = "old_tree";
        let court = table("courtyard", 1, 0, None);
        assert_ne!(court.options(mixed), base.options(mixed));
        for signal in [
            table("crypts", 1, 1, None),
            table("crypts", 1, 0, Some("cc_hive")),
            table("crypts", 1, 0, Some("bloodflowers")),
        ] {
            assert_eq!(signal.options(mixed), court.options(mixed));
        }
    }
}
