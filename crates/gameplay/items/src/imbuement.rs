//! IMBUE-FORGE0 §3/§4/§6 rules. These are data, not access or mutation authority.
//!
//! D1163 allows every tier on every slot-bearing item. Content must still admit
//! the category, and shrine use independently requires quest and Premium checks.
//! The reference content tier enum (Two/Three/Ten) is not a runtime tier codec.

oteryn_gameplay_domain::content_profile!(include_str!("../../../../content/items/imbuement-costs.json"),
    imbuement_clear_gold: u64,
    imbuement_etcher_item_id: u32,
    blank_imbuement_scroll_item_id: u32,
    blank_imbuement_scroll_gold: u64,
    blank_imbuement_scroll_tomes: u32,
);

#[test]
fn loads_imbuement_costs() -> Result<(), serde_json::Error> {
    let json: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../content/items/imbuement-costs.json"
    ))?;
    assert_eq!(
        json,
        serde_json::json!({
            "imbuement_clear_gold": PROFILE.imbuement_clear_gold,
            "imbuement_etcher_item_id": PROFILE.imbuement_etcher_item_id,
            "blank_imbuement_scroll_item_id": PROFILE.blank_imbuement_scroll_item_id,
            "blank_imbuement_scroll_gold": PROFILE.blank_imbuement_scroll_gold,
            "blank_imbuement_scroll_tomes": PROFILE.blank_imbuement_scroll_tomes,
        })
    );
    Ok(())
}

use oteryn_gameplay_content::content::item_abilities::AbilitySkill;

/// Twenty hours of eligible equipped time, never wall-clock/offline time.
/// Reference: `docs/reference/tibia-manual/characters.md` §5.1.8.
pub const IMBUEMENT_DURATION_MS: u64 = 72_000_000;
/// Reference: `docs/reference/tibia-manual/characters.md` §5.1.8.
pub const IMBUEMENT_SLOTS_MAX: u8 = 3;
/// Accepted accounting rule IMBUE-FORGE0 §4.3/R1.
pub const IMBUEMENT_CHECKPOINT_INTERVAL_MS: u64 = 60_000;

/// Speed and capacity consume while equipped and online (TibiaWiki, Imbuing).
/// Combat categories follow the fight state, including a fight hidden by a PZ.
/// Paralysis deflection keeps pinned Canary's non-aggressive classification
/// (47dfd51f, imbuements.xml category 19); not verified against Global.
pub fn consumes_elapsed(category: u8, in_combat: bool) -> bool {
    matches!(category, FEATHERWEIGHT_CATEGORY | 9 | 12 | 25) || in_combat
}

/// Zero-based durable category for native family 9.
pub const FEATHERWEIGHT_CATEGORY: u8 = 8;

/// Additive effects of the native catalogue's stored categories (family minus one).
#[derive(Clone, Copy)]
pub enum ImbuementBonus {
    Skill { skill: AbilitySkill, points: u32 },
    Speed(i32),
    CapacityPercent(u8),
}

pub fn imbuement_bonus(category: u8, tier: u8) -> Option<ImbuementBonus> {
    let tier = usize::from(tier.checked_sub(1)?);
    let skill = match category {
        FEATHERWEIGHT_CATEGORY => {
            return Some(ImbuementBonus::CapacityPercent(
                *tiers::TIERS.capacity_percent.get(tier)?,
            ));
        }
        9 => {
            return Some(ImbuementBonus::Speed(i32::from(
                *tiers::TIERS.speed.get(tier)?,
            )));
        }
        13 => AbilitySkill::Axe,
        14 => AbilitySkill::Club,
        15 => AbilitySkill::Distance,
        16 => AbilitySkill::Fist,
        17 => AbilitySkill::MagicLevel,
        18 => AbilitySkill::Shield,
        19 => AbilitySkill::Sword,
        _ => return None,
    };
    Some(ImbuementBonus::Skill {
        skill,
        points: u32::from(*tiers::TIERS.skill_points.get(tier)?),
    })
}

// Single-slot shrine removal; the 30,000-gold cleansing item in news 8396 is separate.
// Reference: imports/canary/imbuements-xml/imbuements.xml (47dfd51f).
pub const IMBUEMENT_CLEAR_GOLD: u64 = PROFILE.imbuement_clear_gold;

/// Global item ids used by the item lifecycle.  These are deliberately kept beside the
/// recipe catalogue: callers must not infer scroll meaning from a contiguous id range (the
/// upstream order is not the recipe/family order).
pub const IMBUEMENT_ETCHER_ITEM_ID: u32 = PROFILE.imbuement_etcher_item_id;
pub const BLANK_IMBUEMENT_SCROLL_ITEM_ID: u32 = PROFILE.blank_imbuement_scroll_item_id;
pub const BLANK_IMBUEMENT_SCROLL_GOLD: u64 = PROFILE.blank_imbuement_scroll_gold;
pub const BLANK_IMBUEMENT_SCROLL_TOMES: u32 = PROFILE.blank_imbuement_scroll_tomes;

/// The recipe carried by a filled scroll.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ImbuementScroll {
    pub item_id: u32,
    pub family: u8,
    pub tier: u8,
}

/// Parses the large embedded content of this module before the node serves.
pub fn preload_content() {
    std::sync::LazyLock::force(&IMBUEMENT_SCROLLS);
}

/// All 24 Powerful and 24 Intricate scrolls available for shrine inscription.
/// Basic scrolls exist as items from Soulpit and Echo and are not inscribed at the shrine.
/// Crystal 201189f8: src/creatures/players/imbuements/imbuements.cpp:420.
/// IDs are from pinned Canary items.xml.
/// Ordered by (family, tier), as required by the shrine wire window.
#[allow(clippy::expect_used)] // The embedded recipe and item catalogues must agree.
pub static IMBUEMENT_SCROLLS: std::sync::LazyLock<Vec<ImbuementScroll>> =
    std::sync::LazyLock::new(|| {
        // Project just the scroll identities from the full ruleset. Iterate the generated
        // recipes, not the alphabetically ordered definitions, for the shrine wire order.
        let catalogue: serde_json::Value = serde_json::from_str(include_str!(
            "../../../../rulesets/items/imbuements/catalogue.json"
        ))
        .expect("imbuement catalogue");
        let definitions = catalogue["definitions"]
            .as_array()
            .expect("imbuement definitions");
        IMBUEMENT_RECIPES
            .iter()
            .filter(|recipe| matches!(recipe.tier, 2 | 3))
            .map(|recipe| {
                let name = recipe
                    .key
                    .strip_prefix("oteryn:imbuement.")
                    .expect("recipe key");
                let item_id = definitions
                    .iter()
                    .find(|row| row["candidate_key"] == name)
                    .and_then(|row| row["tiers"].as_array())
                    .and_then(|tiers| tiers.iter().find(|row| row["tier"] == recipe.tier))
                    .and_then(|tier| tier["scroll_item"]["key"].as_str())
                    .and_then(|key| key.strip_prefix("oteryn:item.tibia.i"))
                    .and_then(|id| id.parse().ok())
                    .expect("missing shrine scroll");
                ImbuementScroll {
                    item_id,
                    family: recipe.family,
                    tier: recipe.tier,
                }
            })
            .collect()
    });

pub fn imbuement_scroll(item_id: u32) -> Option<ImbuementScroll> {
    IMBUEMENT_SCROLLS
        .iter()
        .chain(&catalogue::BASIC_IMBUEMENT_SCROLLS)
        .copied()
        .find(|scroll| scroll.item_id == item_id)
}

/// Find a filled scroll that the shrine can inscribe.
pub fn scroll_for_imbuement(family: u8, tier: u8) -> Option<ImbuementScroll> {
    IMBUEMENT_SCROLLS
        .iter()
        .copied()
        .find(|scroll| scroll.family == family && scroll.tier == tier)
}

/// Qualify blank-scroll inscription before the atomic material/gold/blank-to-filled write.
/// Creator access applies here (unlike use by the eventual recipient), and only tiers which
/// actually have a filled-scroll definition are admitted.
pub fn qualify_scroll_inscription(
    family: u8,
    tier: u8,
    creator_eligible: bool,
    at_shrine: bool,
) -> Option<(ImbuementScroll, &'static ImbuementRecipe)> {
    if !creator_eligible || !at_shrine {
        return None;
    }
    let scroll = scroll_for_imbuement(family, tier)?;
    Some((scroll, imbuement_recipe(family, tier)?))
}

/// Albinius' purchase gate. The caller remains responsible for atomically exchanging the price
/// and five tomes for the blank scroll; this predicate cannot grant or mint an item.
pub const fn can_buy_blank_imbuement_scroll(
    world_quest_complete: bool,
    heavy_old_tomes: u32,
) -> bool {
    world_quest_complete && heavy_old_tomes >= BLANK_IMBUEMENT_SCROLL_TOMES
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
#[repr(u8)]
pub enum ImbuementTier {
    Basic = 1,
    Intricate = 2,
    Powerful = 3,
}

/// Reference prices remain content defaults (PARITY_PENDING), not permission to
/// charge a fee. A writer must bind the admitted content revision and materials.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ImbuementTierRules {
    pub tier: ImbuementTier,
    pub apply_gold: u64,
    pub requires_premium: bool,
    pub success_percent: u8,
}

// Prices: tibia.com news 8396 (current application fees).
// Success: IMBUE-FORGE0 §3, architect ruling R2: always succeeds, no protection.
// Canary's XML percent=90/70/50 is unused by Player::onApplyImbuement:
// https://github.com/opentibiabr/canary/blob/04b83b51/src/creatures/players/player.cpp
pub const IMBUEMENT_TIER_RULES: [ImbuementTierRules; 3] = tiers::TIERS.rules;

/// Decoded while the crate compiles, because callers use the rules as a constant. The rows
/// hold flags, which `content_profile!` does not read.
mod tiers {
    use super::{ImbuementTier, ImbuementTierRules};
    use oteryn_gameplay_domain::domain::const_json::ConstJson;

    pub(super) struct Tiers {
        pub(super) rules: [ImbuementTierRules; 3],
        pub(super) capacity_percent: [u8; 3],
        pub(super) speed: [u8; 3],
        pub(super) skill_points: [u8; 3],
    }

    const fn rule(json: &mut ConstJson, tier: ImbuementTier, name: &str) -> ImbuementTierRules {
        json.token(b'{');
        json.field("tier");
        json.literal(name);
        json.next_field("apply_gold");
        let apply_gold = json.u64();
        json.next_field("requires_premium");
        let requires_premium = json.boolean();
        json.next_field("success_percent");
        let success_percent = json.u8();
        json.token(b'}');
        ImbuementTierRules {
            tier,
            apply_gold,
            requires_premium,
            success_percent,
        }
    }

    const fn amounts(json: &mut ConstJson) -> [u8; 3] {
        json.token(b'[');
        let basic = json.u8();
        json.token(b',');
        let intricate = json.u8();
        json.token(b',');
        let powerful = json.u8();
        json.token(b']');
        [basic, intricate, powerful]
    }

    pub(super) const TIERS: Tiers = {
        let mut json = ConstJson::new(include_str!(
            "../../../../content/items/imbuement-tiers.json"
        ));
        json.token(b'{');
        json.field("tiers");
        json.token(b'[');
        let basic = rule(&mut json, ImbuementTier::Basic, "basic");
        json.token(b',');
        let intricate = rule(&mut json, ImbuementTier::Intricate, "intricate");
        json.token(b',');
        let powerful = rule(&mut json, ImbuementTier::Powerful, "powerful");
        json.token(b']');
        json.next_field("capacity_percent");
        let capacity_percent = amounts(&mut json);
        json.next_field("speed");
        let speed = amounts(&mut json);
        json.next_field("skill_points");
        let skill_points = amounts(&mut json);
        json.finish_object();
        Tiers {
            rules: [basic, intricate, powerful],
            capacity_percent,
            speed,
            skill_points,
        }
    };

    #[test]
    fn loads_imbuement_tiers() -> Result<(), serde_json::Error> {
        let json: serde_json::Value = serde_json::from_str(include_str!(
            "../../../../content/items/imbuement-tiers.json"
        ))?;
        let names = ["basic", "intricate", "powerful"];
        let rules: Vec<_> = TIERS
            .rules
            .iter()
            .zip(names)
            .map(|(rule, tier)| {
                serde_json::json!({
                    "tier": tier,
                    "apply_gold": rule.apply_gold,
                    "requires_premium": rule.requires_premium,
                    "success_percent": rule.success_percent,
                })
            })
            .collect();
        assert_eq!(
            json,
            serde_json::json!({
                "tiers": rules,
                "capacity_percent": TIERS.capacity_percent,
                "speed": TIERS.speed,
                "skill_points": TIERS.skill_points,
            })
        );
        Ok(())
    }
}

/// One applicable family and tier with its cumulative material list
/// (`IMBUEMENT_RECIPES`, generated from the pinned Canary catalogue).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ImbuementRecipe {
    /// Wire family 1-20; the durable category is `family - 1`.
    pub family: u8,
    pub tier: u8,
    pub key: &'static str,
    pub requires_premium: bool,
    pub apply_gold: u64,
    /// `(material item key, count)`, each consumed from one main-backpack stack.
    pub materials: &'static [(&'static str, u32)],
}

#[path = "imbuement_catalogue.rs"]
mod catalogue;
pub use catalogue::{IMBUEMENT_CATALOGUE_REVISION, IMBUEMENT_RECIPES};

/// The catalogue recipe of one family and tier.
pub fn imbuement_recipe(family: u8, tier: u8) -> Option<&'static ImbuementRecipe> {
    // Family 13 is the pre-catalogue paralysis family; existing items remain readable.
    let family = if family == 13 { 26 } else { family };
    IMBUEMENT_RECIPES
        .binary_search_by_key(&(family, tier), |recipe| (recipe.family, recipe.tier))
        .ok()
        .map(|index| &IMBUEMENT_RECIPES[index])
}

#[cfg(test)]
#[test]
fn scroll_catalogue_invariants() {
    assert_eq!(IMBUEMENT_SCROLLS.len(), 48);
    assert!(
        IMBUEMENT_SCROLLS
            .windows(2)
            .all(|w| (w[0].family, w[0].tier) < (w[1].family, w[1].tier))
    );
}

#[cfg(test)]
#[path = "imbuement_tests.rs"]
mod tests;

/// Elemental conversions conflict with each other and legacy family 2.
/// Legacy paralysis and Vibrancy likewise share one exclusion group.
pub const fn imbuement_category_group(category: u8) -> u8 {
    match category {
        20..=24 => 1,
        25 => 12,
        other => other,
    }
}
