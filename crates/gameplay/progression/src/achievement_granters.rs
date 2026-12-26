//! Counted achievements on committed gameplay actions.
//! Crystal `201189f`: `data-global/scripts/actions/tools/skinning.lua:176-201,317-321`,
//! `data-global/scripts/actions/other/fishing.lua:290-314`,
//! `data-global/scripts/actions/other/mechanical_fishing.lua:348-372`, and
//! `data/npclib/npc_system/modules.lua:243-245`;
//! rust success is `data/scripts/actions/items/rust_remover.lua:104-107`.
use crate::item_use_achievement::Counted;

pub const CRAFT_SOURCE_KIND: &str = "oteryn:item-craft";
pub const TERRAIN_TOOL_SOURCE_KIND: &str = "oteryn:terrain-tool";
pub const TRAVEL_SOURCE_KIND: &str = "oteryn:npc-travel";
pub const TRANSFORM_SOURCE_KIND: &str = "oteryn:consume-transform";

pub const HERE_FISHY_FISHY: Counted = Counted {
    key: "oteryn:achievement/here_fishy_fishy",
    total: 250,
};
pub const EXQUISITE_TASTE: Counted = Counted {
    key: "oteryn:achievement/exquisite_taste",
    total: 250,
};
pub const SKIN_DEEP: Counted = Counted {
    key: "oteryn:achievement/skin_deep",
    total: 500,
};
pub const ASHES_TO_DUST: Counted = Counted {
    key: "oteryn:achievement/ashes_to_dust",
    total: 500,
};
pub const SHIPS_KOBOLD: Counted = Counted {
    key: "oteryn:achievement/ship_s_kobold",
    total: 1250,
};
pub const POLISHER: Counted = Counted {
    key: "oteryn:achievement/polisher",
    total: 1000,
};

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Catalogue<'a> {
    #[serde(rename = "source")]
    _source: &'a str,
    dough: [&'a str; 2],
    bundles: [&'a str; 3],
    shovels: [&'a str; 5],
    piles: [u32; 5],
    rods: [&'a str; 2],
    rare_fish: [u16; 3],
    knives: [&'a str; 2],
    dust: [u16; 2],
    figurines: [u16; 2],
    fish: u16,
}

// A malformed embedded catalogue is a build defect.
#[allow(clippy::expect_used)]
static CATALOGUE: std::sync::LazyLock<Catalogue<'static>> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../content/achievements/item-granters.json"
    ))
    .expect("invalid embedded item-granters catalogue")
});

/// Only a committed oven recipe counts. TibiaWiki achievement pages
/// 62798@753222 and 62794@753351 define the plain and chocolate thresholds.
pub fn baking(recipe: &str) -> Option<Counted> {
    let (dough, _) = recipe
        .strip_prefix("oteryn:item-conversion.bake-")?
        .split_once('-')?;
    match dough {
        _ if dough == CATALOGUE.dough[0] => Some(THE_CAKES_THE_TRUTH),
        _ if dough == CATALOGUE.dough[1] => Some(Counted {
            key: "oteryn:achievement/sweet_tooth",
            total: 10,
        }),
        _ => None,
    }
}

pub const COLD_AS_ICE: Counted = Counted {
    key: "oteryn:achievement/cold_as_ice",
    total: 10,
};
pub const COOKIE_MONSTER: Counted = Counted {
    key: "oteryn:achievement/cookie_monster",
    total: 20,
};
pub const HAPPY_FARMER: Counted = Counted {
    key: "oteryn:achievement/happy_farmer",
    total: 200,
};
pub const HIGH_FLYER: Counted = Counted {
    key: "oteryn:achievement/high_flyer",
    total: 1000,
};
pub const JINX: Counted = Counted {
    key: "oteryn:achievement/jinx",
    total: 500,
};
pub const MARBLE_MADNESS: Counted = Counted {
    key: "oteryn:achievement/marble_madness",
    total: 5,
};
pub const NATURAL_SWEETENER: Counted = Counted {
    key: "oteryn:achievement/natural_sweetener",
    total: 50,
};
pub const NOTHING_CAN_STOP_ME: Counted = Counted {
    key: "oteryn:achievement/nothing_can_stop_me",
    total: 100,
};
/// Crystal data-global/scripts/lib/register_actions.lua:432.
pub const GOLD_DIGGER: Counted = Counted {
    key: "oteryn:achievement/gold_digger",
    total: 100,
};
/// Crystal data-global/scripts/lib/register_actions.lua:420.
pub const THE_UNDERTAKER: Counted = Counted {
    key: "oteryn:achievement/the_undertaker",
    total: 500,
};
pub const SANTAS_LIL_HELPER: Counted = Counted {
    key: "oteryn:achievement/santa_s_li_l_helper",
    total: 25,
};
/// TibiaWiki BR, Their Master's Voice World Change, rev 404835.
pub const SLIMER: Counted = Counted {
    key: "oteryn:achievement/slimer",
    total: 500,
};
pub const STEAMPUNKED: Counted = Counted {
    key: "oteryn:achievement/steampunked",
    total: 100,
};
pub const THE_CAKES_THE_TRUTH: Counted = Counted {
    key: "oteryn:achievement/the_cake_s_the_truth",
    total: 30,
};
pub const INTERIOR_DECORATOR: Counted = Counted {
    key: "oteryn:achievement/interior_decorator",
    total: 1000,
};
pub const THE_SNOWMAN: Counted = Counted {
    key: "oteryn:achievement/the_snowman",
    total: 100,
};

/// TibiaWiki page 62638, revision 753138: every colour of opened Christmas Bundle counts once.
pub fn christmas_bundle(key: &str) -> Option<Counted> {
    CATALOGUE
        .bundles
        .contains(&key)
        .then_some(SANTAS_LIL_HELPER)
}

/// A shovel, or a Secret Agent tool used as one, opened a pile of the donor's `holes` list
/// (Crystal data-global/scripts/lib/register_actions.lua:6,411-420). A pick does not count.
pub fn stone_pile(tool_key: &str, before: u32, after: u32) -> Option<Counted> {
    (CATALOGUE.shovels.contains(&tool_key)
        && CATALOGUE.piles.contains(&before)
        && before.checked_add(1) == Some(after))
    .then_some(THE_UNDERTAKER)
}

/// Classify a successful, owner-validated gathering outcome. The existing gathering
/// rules own the permitted tool/target pairs and their yield; this is not a second
/// admission table. An unsuccessful corpse attempt and an unfinished ice sculpture
/// have no inventory yield and therefore advance no Achievement.
pub fn gathering(tool_key: &str, yield_item: Option<u16>) -> Option<Counted> {
    let item = yield_item?;
    if CATALOGUE.rods.contains(&tool_key) {
        if item == CATALOGUE.fish {
            return Some(HERE_FISHY_FISHY);
        }
        return CATALOGUE
            .rare_fish
            .contains(&item)
            .then_some(EXQUISITE_TASTE);
    }
    if !CATALOGUE.knives.contains(&tool_key) {
        return None;
    }
    if CATALOGUE.dust.contains(&item) {
        return Some(ASHES_TO_DUST);
    }
    let [first, last] = CATALOGUE.figurines;
    (!(first..=last).contains(&item)).then_some(SKIN_DEEP)
}

#[cfg(test)]
#[test]
fn granter_catalogue_invariants() {
    fn distinct<T: Ord>(rows: &[T]) -> usize {
        rows.iter().collect::<std::collections::BTreeSet<_>>().len()
    }

    assert_eq!(distinct(&CATALOGUE.dough), 2);
    assert_eq!(distinct(&CATALOGUE.bundles), 3);
    assert_eq!(distinct(&CATALOGUE.shovels), 5);
    assert_eq!(distinct(&CATALOGUE.piles), 5);
    assert_eq!(distinct(&CATALOGUE.rods), 2);
    assert_eq!(distinct(&CATALOGUE.rare_fish), 3);
    assert_eq!(distinct(&CATALOGUE.knives), 2);
    assert_eq!(distinct(&CATALOGUE.dust), 2);
    assert_eq!(distinct(&CATALOGUE.figurines), 2);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_shovel_on_a_stone_pile_counts_for_the_undertaker() {
        let shovel = "oteryn:item.tibia.i3457";
        for pile in [593, 606, 608, 867, 21341] {
            assert_eq!(stone_pile(shovel, pile, pile + 1), Some(THE_UNDERTAKER));
            assert_eq!(stone_pile("oteryn:item.tibia.i3456", pile, pile + 1), None);
        }
        assert_eq!(stone_pile(shovel, 231, 615), None);
        assert_eq!(stone_pile(shovel, 7749, 594), None);
    }

    #[test]
    fn p11_both_rods_distinguish_common_and_all_three_rare_fish() {
        for tool in ["oteryn:item.tibia.i3483", "oteryn:item.tibia.i9306"] {
            assert_eq!(gathering(tool, Some(3578)), Some(HERE_FISHY_FISHY));
            for fish in [7158, 3580, 7159] {
                assert_eq!(gathering(tool, Some(fish)), Some(EXQUISITE_TASTE));
            }
            assert_eq!(gathering(tool, None), None);
            assert_eq!(gathering(tool, Some(5878)), None);
        }
    }

    #[test]
    fn p11_skinning_counts_only_successful_inventory_yields_and_separates_dust() {
        for tool in ["oteryn:item.tibia.i5908", "oteryn:item.tibia.i5942"] {
            for skin in [5878, 5876, 5877, 5948, 5893, 5925, 24842, 6017] {
                assert_eq!(gathering(tool, Some(skin)), Some(SKIN_DEEP));
            }
            for dust in [5905, 5906] {
                assert_eq!(gathering(tool, Some(dust)), Some(ASHES_TO_DUST));
            }
            assert_eq!(gathering(tool, None), None);
        }
        assert_eq!(gathering("oteryn:item.tibia.i3604", Some(3578)), None);
    }

    #[test]
    fn marble_figurines_do_not_advance_corpse_skinning_achievements() {
        // Crystal 201189f, skinning.lua:176-201 returns from marble handling
        // before the corpse-only Skin-Deep / Ashes to Dust counters at 317-321.
        for tool in ["oteryn:item.tibia.i5908", "oteryn:item.tibia.i5942"] {
            for figurine in [10427, 10428, 10429] {
                assert_eq!(gathering(tool, Some(figurine)), None);
            }
        }
    }

    #[test]
    fn slimer_matches_the_published_threshold_and_catalogue()
    -> Result<(), crate::achievement_catalogue::AchievementCatalogueError> {
        let catalogue =
            crate::achievement_catalogue::parse_shards(&crate::achievement_catalogue::SHARDS)?;
        assert_eq!(SLIMER.total, 500);
        assert!(
            catalogue
                .get(SLIMER.key)
                .is_some_and(|entry| !entry.retired && entry.name == "Slimer")
        );
        Ok(())
    }

    #[test]
    fn p11_every_counted_key_and_threshold_matches_the_donor_catalogue()
    -> Result<(), crate::achievement_catalogue::AchievementCatalogueError> {
        let catalogue =
            crate::achievement_catalogue::parse_shards(&crate::achievement_catalogue::SHARDS)?;
        for (rule, name, total) in [
            (HERE_FISHY_FISHY, "Here, Fishy Fishy!", 250),
            (EXQUISITE_TASTE, "Exquisite Taste", 250),
            (SKIN_DEEP, "Skin-Deep", 500),
            (ASHES_TO_DUST, "Ashes to Dust", 500),
            (SHIPS_KOBOLD, "Ship's Kobold", 1250),
            (POLISHER, "Polisher", 1000),
            (COLD_AS_ICE, "Cold as Ice", 10),
            (COOKIE_MONSTER, "Cookie Monster", 20),
            (GOLD_DIGGER, "Gold Digger", 100),
            (THE_UNDERTAKER, "The Undertaker", 500),
            (HAPPY_FARMER, "Happy Farmer", 200),
            (HIGH_FLYER, "High-Flyer", 1000),
            (JINX, "Jinx", 500),
            (MARBLE_MADNESS, "Marble Madness", 5),
            (NATURAL_SWEETENER, "Natural Sweetener", 50),
            (NOTHING_CAN_STOP_ME, "Nothing Can Stop Me", 100),
            (SANTAS_LIL_HELPER, "Santa's Li'l Helper", 25),
            (STEAMPUNKED, "Steampunked", 100),
            (THE_CAKES_THE_TRUTH, "The Cake's the Truth", 30),
            (THE_SNOWMAN, "The Snowman", 100),
            (INTERIOR_DECORATOR, "Interior Decorator", 1000),
        ] {
            assert_eq!(rule.total, total);
            assert!(
                catalogue
                    .get(rule.key)
                    .is_some_and(|entry| !entry.retired && entry.name == name)
            );
        }
        Ok(())
    }
}
