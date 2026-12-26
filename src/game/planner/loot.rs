//! Expected quantities from the base game and Crimson Court curio CSVs.
//! Keep the vanilla tables embedded so planning also works without game files.
//! Count individual heirlooms, gold stacks and gems only. Excluded drops
//! keep their weight in the denominator of each mixed loot table.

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

    fn scaled(self, numerator: i64, denominator: i64) -> Self {
        let scale = |n| (n * numerator + denominator / 2) / denominator;
        Self {
            heirloom: scale(self.heirloom),
            wealth: scale(self.wealth),
        }
    }

    fn draws(self, count: i64) -> Self {
        self.scaled(count, 1)
    }
}

pub(super) struct LootTables {
    heirloom: LootUnits,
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

        // A snapshot has no DLC flags. Use the Blood override for A only
        // when the expedition shows evidence of Crimson Court.
        let crimson = snap.dungeon_id == "courtyard"
            || snap.supply_count("the_blood") > 0
            || snap.map.areas.values().flat_map(|a| &a.tiles).any(|t| {
                t.curio
                    .as_ref()
                    .and_then(|c| c.id.as_deref())
                    .is_some_and(|id| canonical_curio_id(id).starts_with("cc_"))
            });
        let common = heirloom.draws(48).add(LootUnits::WEALTH.draws(50 + 38));
        let blood = if crimson { 4 } else { 0 };
        let any = common.scaled(1, 174 + blood);
        let courtyard = common.scaled(1, 180);
        Self {
            heirloom,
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
        let w = LootUnits::WEALTH;
        // CH and GH share the same weights. CT and GT include one trinket
        // per ten entries, and two of the five CS entries are supplies.
        let ch = w.draws(3).add(h.draws(2)).scaled(1, 5);
        let ct = w.scaled(9, 10);
        let gt = ct;
        let cs = w.scaled(3, 5);
        let id = match curio {
            _ if content.is_quest_content() => return Profile::EMPTY,
            Some(c) if c.is_quest => return Profile::EMPTY,
            _ if content == TileContent::SecretTreasure => "secret_stash",
            Some(c) => canonical_curio_id(c.id.as_deref().unwrap_or_default()),
            None => return Profile::EMPTY,
        };

        // Only include interactions with no negative outcomes. Weight loot
        // by its probability, counting all non-loot outcomes as zero.
        let mut profile = match id {
            "secret_stash" => Profile::bare(w.draws(3))
                .with("skeleton_key", Outcome::secret_key_items(w.draws(3)))
                .treasure(),
            "heirloom_chest" => Profile::EMPTY
                .with_items("skeleton_key", h.draws(4))
                .with_items("antivenom", h.draws(3))
                .treasure(),
            "locked_display_cabinet" => Profile::EMPTY
                .with_items("skeleton_key", ch.draws(3).add(w.draws(2)))
                .with_items("shovel", ch.draws(2).add(w.draws(2)))
                .treasure(),
            "locked_sarcophagus" => Profile::EMPTY
                .with_items("skeleton_key", ch.draws(2).add(ct))
                .with_items("shovel", ch.add(ct))
                .treasure(),
            "locked_strongbox" => Profile::EMPTY
                .with_items("skeleton_key", a.draws(3))
                .with_items("shovel", a.draws(4).scaled(1, 3))
                .treasure(),
            "trinket_chest" => Profile::EMPTY
                .with_items("skeleton_key", h.draws(2).add(a))
                .treasure(),
            "cc_treasure_chest" => Profile::bare(a.add(w))
                .with_items("skeleton_key", h.draws(2).add(a))
                .treasure(),
            "lost_luggage" => Profile::EMPTY
                .with_items("skeleton_key", a.draws(3))
                .with_items("antivenom", a.draws(3))
                .treasure(),
            "shallow_grave" => Profile::EMPTY.with_items("shovel", ch.draws(3)).treasure(),
            "barnacle_crusted_chest" => Profile::EMPTY.with_items("shovel", a.draws(3)).treasure(),
            "giant_oyster" => Profile::EMPTY.with_items("shovel", ct.draws(3)).treasure(),
            "giant_fish_carcass" => Profile::EMPTY
                .with_items("medicinal_herbs", gt.draws(2).add(w))
                .treasure(),
            "crate" => Profile::bare(h.scaled(3, 4)),
            "sack" => Profile::bare(w.scaled(3, 4)),
            "discarded_pack" => Profile::bare(w.draws(2).scaled(3, 5)),
            "ancient_coffin" => Profile::bare(ch), // 50% of 2 CH
            "holy_fountain" => Profile::bare(w),   // 50% of 2 B
            "ancestors_knapsack" => Profile::bare(w.draws(5)),
            "decorative_urn" => {
                Profile::EMPTY.with_items("holy_water", gt.draws(2).add(w.draws(2)))
            }
            "old_tree" => Profile::EMPTY.with_items("antivenom", a.draws(3)),
            "iron_maiden" => Profile::EMPTY.with_items("medicinal_herbs", a.draws(2)),
            "pile_of_bones" => Profile::EMPTY.with_items("holy_water", a.draws(2)),
            "mummified_remains" => Profile::EMPTY.with_items("bandage", ct.draws(2)),
            "knife_rack" => Profile::EMPTY.with_items("bandage", w.draws(2)),
            "cosmic_spiderweb" => Profile::EMPTY.with_items("bandage", w.draws(2).add(gt)),
            "alchemy_table" => Profile::EMPTY.with_items("medicinal_herbs", w.draws(2)),
            "dinner_cart" => Profile::EMPTY.with_items("medicinal_herbs", ct),
            "cc_food_cart" | "makeshift_dining_table" => {
                Profile::EMPTY.with_items("medicinal_herbs", cs)
            }
            "cc_hive" => Profile::EMPTY.with_items("torch", self.courtyard.draws(2).add(a)),
            "cc_bone_pile" => Profile::EMPTY.with_items("bandage", self.courtyard),
            "cc_bloodflower" => Profile::EMPTY.with_items("shovel", h.draws(2).add(a)),
            "cc_hammer_game" => Profile::EMPTY.with_items("shovel", h.draws(3)),
            _ => Profile::EMPTY,
        };
        profile.is_treasure |= content == TileContent::BattleAndTreasure;
        profile
    }
}

impl CurioYieldProfile {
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
