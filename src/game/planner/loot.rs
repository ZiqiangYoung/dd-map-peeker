//! Expected quantities from the base game and Crimson Court curio CSVs.
//! Keep the vanilla tables embedded so planning also works without game files.
//! Wealth counts gold stacks, gems and trinkets. Provisions and heirlooms count
//! individual items, including the amount field of each loot table entry.

use super::{CurioOutcome, CurioYieldProfile, ExpeditionSnapshot, LootUnits, TileContent};
use crate::game::catalog::canonical_curio_id;
use crate::game::model::CurioInfo;

impl LootUnits {
    const HEIRLOOM: Self = Self {
        heirloom: Self::SCALE,
        ..Self::ZERO
    };
    const WEALTH: Self = Self {
        wealth: Self::SCALE,
        ..Self::ZERO
    };
    const FOOD: Self = Self {
        food: Self::SCALE,
        ..Self::ZERO
    };
    const OTHER: Self = Self {
        other: Self::SCALE,
        ..Self::ZERO
    };

    fn scaled(self, numerator: i64, denominator: i64) -> Self {
        let scale = |n| (n * numerator + denominator / 2) / denominator;
        Self {
            heirloom: scale(self.heirloom),
            wealth: scale(self.wealth),
            food: scale(self.food),
            other: scale(self.other),
        }
    }

    fn draws(self, count: i64) -> Self {
        self.scaled(count, 1)
    }
}

pub(super) struct LootTables {
    heirloom: LootUnits,
    provisions: LootUnits,
    supplies: LootUnits,
    any: LootUnits,
    courtyard: LootUnits,
}

impl LootTables {
    pub(super) fn new(snap: &ExpeditionSnapshot) -> Self {
        // H in loot/loot.json. Busts and deeds have the same stack size.
        let (bust_or_deed, portrait, crest) = match snap.difficulty {
            ..=2 => (2, 1, 4),
            3..=4 => (3, 2, 6),
            _ => (4, 2, 8),
        };
        let (bd_weight, portrait_weight, crest_weight) = match snap.dungeon_id.as_str() {
            _ if snap.difficulty >= 6 => (3, 1, 2),
            "crypts" | "weald" => (4, 1, 3),
            "warrens" => (2, 3, 3),
            _ => (2, 1, 3), // Cove, Courtyard and fallback for unknown regions
        };
        let heirloom = LootUnits::HEIRLOOM.scaled(
            bust_or_deed * bd_weight + portrait * portrait_weight + crest * crest_weight,
            bd_weight + portrait_weight + crest_weight,
        );
        let provisions = LootUnits::FOOD.scaled(3 * 2 + 3 * 4 + 2 * 6 + 8, 3 + 3 + 2 + 1);

        // S and A in common_overrides.loot.json. A snapshot has no DLC flags,
        // so only use the Blood overrides when the expedition shows evidence of them.
        let crimson = snap.dungeon_id == "courtyard"
            || snap.supply_count("the_blood") > 0
            || snap.map.areas.values().flat_map(|a| &a.tiles).any(|t| {
                t.curio
                    .as_ref()
                    .and_then(|c| c.id.as_deref())
                    .is_some_and(|id| canonical_curio_id(id).starts_with("cc_"))
            });
        let supplies = if crimson {
            LootUnits::FOOD
                .draws(24)
                .add(LootUnits::OTHER.draws(34))
                .scaled(1, 46)
        } else {
            LootUnits::FOOD
                .draws(6)
                .add(LootUnits::OTHER.draws(8))
                .scaled(1, 11)
        };
        let common = heirloom
            .draws(48)
            .add(LootUnits::WEALTH.draws(50 + 38 + 8))
            .add(supplies.draws(28));
        let blood = if crimson { 4 } else { 0 };
        let any = common
            .add(LootUnits::OTHER.draws(2 + blood))
            .scaled(1, 174 + blood);
        // A_COURTYARD adds a court trinket and seven Blood entries, no journal.
        let courtyard = common
            .add(LootUnits::WEALTH)
            .add(LootUnits::OTHER.draws(7))
            .scaled(1, 180);
        Self {
            heirloom,
            provisions,
            supplies,
            any,
            courtyard,
        }
    }

    pub(super) fn profile(
        &self,
        content: TileContent,
        curio: Option<&CurioInfo>,
    ) -> CurioYieldProfile {
        use CurioOutcome as Outcome;
        use CurioYieldProfile as Profile;
        let h = self.heirloom;
        let a = self.any;
        let p = self.provisions;
        let s = self.supplies;
        let w = LootUnits::WEALTH;
        let other = LootUnits::OTHER;
        // CH and GH have 3 wealth entries per 2 heirloom entries. B, CT and
        // GT draw only wealth. CS has 3 gold entries per 2 supply entries.
        let ch = w.draws(3).add(h.draws(2)).scaled(1, 5);
        let cs = w.draws(3).add(s.draws(2)).scaled(1, 5);
        let blood_low = other.scaled(1, 9);
        let id = match curio {
            _ if content == TileContent::SecretTreasure => "secret_stash",
            Some(c) if c.is_quest => return Profile::EMPTY,
            Some(c) => canonical_curio_id(c.id.as_deref().unwrap_or_default()),
            None if content == TileContent::BattleAndTreasure => "unlocked_strongbox",
            None => return Profile::EMPTY,
        };

        // Each loot result column is a separate set of draws. Omit risky
        // interactions that the safe planner skips without the required supply.
        let mut profile = match id {
            "secret_stash" => Profile::bare(w.draws(3))
                .with("skeleton_key", Outcome::secret_key_items(w.draws(3)))
                .treasure(),
            "heirloom_chest" => Profile::bare(h.scaled(3, 2))
                .with_items("skeleton_key", h.draws(4))
                .with_items("antivenom", h.draws(3))
                .treasure(),
            "locked_display_cabinet" => Profile::EMPTY
                .with_items("skeleton_key", ch.draws(3).add(w.draws(2)))
                .with_items("shovel", ch.draws(2).add(w.draws(2)))
                .treasure(),
            "locked_sarcophagus" => Profile::EMPTY
                .with_items("skeleton_key", ch.draws(2).add(w))
                .with_items("shovel", ch.add(w))
                .treasure(),
            // Shovel and bare each yield 50% x 2 A. The shovel avoids the trap.
            "locked_strongbox" => Profile::bare(a)
                .with_items("skeleton_key", a.draws(3))
                .with("shovel", Outcome::items_and_util(a))
                .treasure(),
            "unlocked_strongbox" => Profile::bare(a.scaled(3, 2)).treasure(),
            "cc_treasure_chest" => Profile::bare(a.add(w.draws(3)))
                .with_items("skeleton_key", h.draws(2).add(a))
                .treasure(),
            "lost_luggage" => Profile::bare(a.draws(4).add(other).scaled(1, 2))
                .with_items("skeleton_key", a.draws(3))
                .with_items("antivenom", a.draws(3))
                .treasure(),
            "shallow_grave" => Profile::EMPTY.with_items("shovel", ch.draws(3)).treasure(),
            "barnacle_crusted_chest" => Profile::EMPTY.with_items("shovel", a.draws(3)).treasure(),
            "giant_oyster" => Profile::EMPTY
                .with_items("shovel", w.draws(3))
                .with("dog_treats", Outcome::util())
                .treasure(),
            "giant_fish_carcass" => Profile::EMPTY
                .with_items("medicinal_herbs", w.draws(3).add(s.draws(2)))
                .treasure(),
            "ancestors_knapsack" => Profile::bare(w.draws(6)),
            "discarded_pack" => Profile::bare(s.add(w.draws(2)).add(other).scaled(3, 5)),
            "ancient_coffin" => Profile::bare(ch),
            "decorative_urn" => Profile::EMPTY.with_items("holy_water", w.draws(4)),
            "old_tree" => Profile::EMPTY.with_items("antivenom", a.draws(3)),
            "cc_hive" => {
                Profile::EMPTY.with_items("torch", self.courtyard.draws(2).add(blood_low).add(a))
            }
            "iron_maiden" => Profile::EMPTY.with_items("medicinal_herbs", a.draws(2)),
            "mummified_remains" => Profile::EMPTY.with_items("bandage", w.draws(2)),
            "knife_rack" => Profile::EMPTY.with_items("bandage", w.draws(2).add(p)),
            "cc_bone_pile" => Profile::EMPTY.with_items("bandage", self.courtyard.add(blood_low)),
            "cosmic_spiderweb" => Profile::EMPTY.with_items("bandage", w.draws(3)),
            "pile_of_bones" => Profile::EMPTY.with_items("holy_water", a.draws(2)),
            "cc_bloodflower" => Profile::EMPTY.with_items("shovel", h.draws(2).add(a)),
            "cc_hammer_game" => Profile::EMPTY.with_items("shovel", h.draws(3)),
            "cc_shrew_elder" => Profile::EMPTY.with_items("the_blood", w.draws(3)),
            "cc_shrew_hooded" => Profile::EMPTY.with_items("the_blood", w.draws(2)),
            "alchemy_table" => Profile::EMPTY
                .with_items("medicinal_herbs", w.draws(2))
                .with("torch", Outcome::util()),
            "cc_wine_crate" => Profile::EMPTY
                .with_items("shovel", other.scaled(27, 26))
                .with("antivenom", Outcome::util()),
            "dinner_cart" => Profile::EMPTY.with_items("medicinal_herbs", p.draws(3).add(w)),
            "cc_food_cart" | "makeshift_dining_table" => {
                Profile::EMPTY.with_items("medicinal_herbs", p.draws(2).add(cs))
            }
            "beast_carcass" => Profile::EMPTY.with_items("medicinal_herbs", p.draws(2)),
            "crate" => Profile::bare(h.scaled(3, 4)),
            "sack" => Profile::bare(w.scaled(3, 4)),
            "sconce" => Profile::bare(other),
            "holy_fountain" => Profile {
                bare: Outcome::items_and_util(w),
                ..Profile::EMPTY
            }
            .with("holy_water", Outcome::util()),
            "eerie_coral" | "moonshine_barrel" => {
                Profile::EMPTY.with("medicinal_herbs", Outcome::util())
            }
            "eldritch_altar" | "troubling_effigy" | "confession_booth" | "cc_damned_fountain"
            | "fish_idol" => Profile::EMPTY.with("holy_water", Outcome::util()),
            "pile_of_scrolls" | "cc_egg_cluster" => Profile::EMPTY.with("torch", Outcome::util()),
            "pristine_fountain" | "altar_of_light" => {
                Profile::UTILITY.with("holy_water", Outcome::util())
            }
            "brackish_tidepool" => Profile::EMPTY.with("antivenom", Outcome::util()),
            "skull_altar" | "ships_figurehead" | "suit_of_armor" => Profile::UTILITY,
            _ => Profile::EMPTY,
        };
        profile.is_treasure |= content == TileContent::BattleAndTreasure;
        profile
    }
}

impl CurioYieldProfile {
    pub(super) const UTILITY: Self = Self {
        bare: CurioOutcome::util(),
        ..Self::EMPTY
    };

    fn bare(loot: LootUnits) -> Self {
        Self {
            bare: CurioOutcome::items(loot),
            ..Self::EMPTY
        }
    }

    fn with(mut self, supply: &'static str, outcome: CurioOutcome) -> Self {
        if self.rec.is_none() {
            self.rec = Some((supply, outcome));
        } else {
            debug_assert!(self.alt.is_none());
            self.alt = Some((supply, outcome));
        }
        self
    }

    fn with_items(self, supply: &'static str, loot: LootUnits) -> Self {
        self.with(supply, CurioOutcome::items(loot))
    }

    fn treasure(mut self) -> Self {
        self.is_treasure = true;
        self
    }
}
