//! Tools of Crystal 201189f8 that are used on one other item and spent with it.
//!
//! The changed item is the source of the receipt and the tool its second input, as for the
//! rust remover. One roll per command decides, so a replay returns the first result.
oteryn_gameplay_domain::content_profile!(include_str!("../../../../../content/items/repair-tools.json"),
    muck_remover: u32,
    string_of_mending: u32,
    moonlight_crystals: u32,
    blockhit: (Key,u16),
    green_rings: (Key,u16),
    magic_green: (Key,u16),
);

#[test]
fn loads_repair_tools() -> Result<(), serde_json::Error> {
    let json: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../content/items/repair-tools.json"
    ))?;
    assert_eq!(
        json,
        serde_json::json!({
            "muck_remover": PROFILE.muck_remover,
            "string_of_mending": PROFILE.string_of_mending,
            "moonlight_crystals": PROFILE.moonlight_crystals,
            "blockhit": PROFILE.blockhit,
            "green_rings": PROFILE.green_rings,
            "magic_green": PROFILE.magic_green,
        })
    );
    Ok(())
}

use super::item_uses::{Cue, effects, output};
use super::{
    AchievementProgress, NativeGameplayState, NoveltyEffects, NoveltyKind, NoveltyPlan,
    TypedDefinitionRef,
};

const DRAW: u8 = 4;
const MUCK_REMOVER: u32 = PROFILE.muck_remover;
const STRING_OF_MENDING: u32 = PROFILE.string_of_mending;
const MOONLIGHT_CRYSTALS: u32 = PROFILE.moonlight_crystals;

const BLOCKHIT: Cue = PROFILE.blockhit;
const GREEN_RINGS: Cue = PROFILE.green_rings;
const MAGIC_GREEN: Cue = PROFILE.magic_green;

/// muck_remover.lua:1-11: the last roll of 1..=9999 of each product.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Catalogue<'a> {
    #[serde(rename = "source")]
    _source: &'a str,
    muck: [(u64, u32, u32); 9],
    tools: [&'a str; 3],
}

// A malformed embedded catalogue is a build defect.
#[allow(clippy::expect_used)]
static CATALOGUE: std::sync::LazyLock<Catalogue<'static>> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!("../../../../../content/items/repairs.json"))
        .expect("invalid embedded repairs catalogue")
});

struct Repair {
    /// None destroys the item.
    product: Option<(u32, u32)>,
    effects: NoveltyEffects,
}

fn id(definition: &TypedDefinitionRef) -> Option<u32> {
    definition
        .production_key
        .strip_prefix("oteryn:item.tibia.i")?
        .parse()
        .ok()
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Repairs<'a> {
    helmet: &'a str,
    achievement: &'a str,
    total: u32,
    failure: &'a str,
    chance: u64,
    muck_target: u32,
    mending_target: u32,
    mending_product: u32,
    moonlight_target: u32,
    moonlight_product: u32,
}

// Invalid embedded content is a build defect. Never use a partial catalogue.
#[allow(clippy::expect_used)]
static REPAIRS: std::sync::LazyLock<Repairs<'static>> = std::sync::LazyLock::new(|| {
    let data: Repairs = serde_json::from_str(include_str!(
        "../../../../../content/items/repair-actions.json"
    ))
    .expect("invalid repair-actions content");
    assert!(data.chance <= 100 && data.total > 0 && !data.failure.is_empty());
    data
});

#[test]
fn loads_repairs() {
    std::sync::LazyLock::force(&REPAIRS);
}

/// Every product a pair can roll.
fn products(tool: u32, target: u32) -> Vec<(u32, u32)> {
    match (tool, target) {
        (MUCK_REMOVER, id) if id == REPAIRS.muck_target => {
            CATALOGUE.muck.map(|(_, id, count)| (id, count)).to_vec()
        }
        (STRING_OF_MENDING, id) if id == REPAIRS.mending_target => {
            vec![(REPAIRS.mending_product, 1)]
        }
        (MOONLIGHT_CRYSTALS, id) if id == REPAIRS.moonlight_target => {
            vec![(REPAIRS.moonlight_product, 1)]
        }
        _ => Vec::new(),
    }
}

/// The wolven helmet takes a moonlight crystal by the enchantment that the player chose from
/// Maeryn: a carried quest recipe, not a repair.
pub fn is_quest_recipe_target(key: &str) -> bool {
    key == REPAIRS.helmet
}

pub fn is_repair_tool(key: &str) -> bool {
    CATALOGUE.tools.contains(&key)
}

fn repair(tool: u32, target: u32, mut draw: impl FnMut(u8, u64) -> Option<u64>) -> Option<Repair> {
    let made = |product: Option<(u32, u32)>, donor, cue| Repair {
        product,
        effects: effects(
            if product.is_some() {
                NoveltyKind::Transform
            } else {
                NoveltyKind::ConsumeEffect
            },
            tool,
            donor,
            None,
            cue,
        ),
    };
    match (tool, target) {
        (MUCK_REMOVER, id) if id == REPAIRS.muck_target => {
            let roll = draw(DRAW, 9999)? + 1;
            let (_, id, count) = CATALOGUE
                .muck
                .into_iter()
                .find(|(last, _, _)| roll <= *last)?;
            let mut repair = made(
                Some((id, count)),
                "data/scripts/actions/items/muck_remover.lua:1-42",
                Some(GREEN_RINGS),
            );
            repair.effects.achievement_progress = vec![AchievementProgress {
                key: REPAIRS.achievement.into(),
                target: REPAIRS.total,
            }];
            Some(repair)
        }
        (STRING_OF_MENDING, id) if id == REPAIRS.mending_target => {
            const DONOR: &str = "data-global/scripts/actions/other/string_of_mending.lua:3-22";
            if draw(DRAW, 100)? < REPAIRS.chance {
                return Some(made(
                    Some((REPAIRS.mending_product, 1)),
                    DONOR,
                    Some(MAGIC_GREEN),
                ));
            }
            let mut broken = made(None, DONOR, Some(BLOCKHIT));
            broken.effects.speech = Some(REPAIRS.failure.into());
            Some(broken)
        }
        // The helmet 22062 is a quest recipe: `is_quest_recipe_target`.
        (MOONLIGHT_CRYSTALS, id) if id == REPAIRS.moonlight_target => Some(made(
            Some((REPAIRS.moonlight_product, 1)),
            "data-global/scripts/actions/object/moonlight_crystals.lua:4-8",
            None,
        )),
        _ => None,
    }
}

/// The use of a tool on one carried item. None for any other pair, and for a product without a
/// native definition: nothing is spent then. All products are checked before the roll; otherwise
/// a refused good roll would be repeated until the item breaks.
pub fn plan_repair(
    native: &NativeGameplayState,
    tool: &TypedDefinitionRef,
    target: &TypedDefinitionRef,
    draw: impl FnMut(u8, u64) -> Option<u64>,
) -> Option<NoveltyPlan> {
    let tool_id = id(tool)?;
    let target_id = id(target)?;
    if products(tool_id, target_id)
        .into_iter()
        .any(|product| output(native, product).is_none())
    {
        return None;
    }
    let Repair { product, effects } = repair(tool_id, target_id, draw)?;
    Some(NoveltyPlan {
        recipe: format!("oteryn:novelty-item.i{tool_id}.v1"),
        outputs: product
            .map(|product| output(native, product))
            .into_iter()
            .collect::<Option<Vec<_>>>()?,
        consume_source: true,
        effects: serde_json::to_value(effects).ok()?,
    })
}

#[cfg(test)]
#[test]
fn muck_catalogue_invariants() {
    assert_eq!(CATALOGUE.muck.len(), 9);
    assert_eq!(CATALOGUE.tools.len(), 3);
    assert!(CATALOGUE.muck.windows(2).all(|w| w[0].0 < w[1].0));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rolled(tool: u32, target: u32, roll: u64) -> Option<Option<(u32, u32)>> {
        repair(tool, target, |domain, upper| {
            (domain == DRAW && roll < upper).then_some(roll)
        })
        .map(|repair| repair.product)
    }

    #[test]
    fn muck_turns_into_the_source_products() -> Result<(), String> {
        let mut counts = std::collections::BTreeMap::new();
        for roll in 0..9999 {
            let Some(Some(product)) = rolled(MUCK_REMOVER, 16_102, roll) else {
                return Err(format!("roll {roll} has no product"));
            };
            *counts.entry(product).or_insert(0) += 1;
        }
        assert_eq!(
            counts.into_iter().collect::<Vec<_>>(),
            [
                ((3041, 1), 1545),
                ((3333, 1), 494),
                ((8050, 1), 296),
                ((16_097, 1), 1536),
                ((16_100, 1), 1644),
                ((16_119, 10), 1411),
                ((16_120, 5), 1500),
                ((16_124, 10), 1447),
                ((16_160, 1), 126),
            ]
        );
        assert_eq!(rolled(MUCK_REMOVER, 16_102, 9999), None);
        Ok(())
    }

    #[test]
    fn a_mended_ring_breaks_at_every_second_use() {
        assert_eq!(rolled(20_208, 12_737, 49), Some(Some((20_182, 1))));
        assert_eq!(rolled(20_208, 12_737, 50), Some(None));
        let broken = repair(20_208, 12_737, |_, _| Some(99)).map(|repair| repair.effects);
        assert_eq!(
            broken.and_then(|effects| effects.speech).as_deref(),
            Some("50% chance, the item was broken.")
        );
    }

    #[test]
    fn every_product_is_checked_before_the_roll() {
        for (tool, target) in [
            (MUCK_REMOVER, 16_102),
            (STRING_OF_MENDING, 12_737),
            (MOONLIGHT_CRYSTALS, 22_060),
        ] {
            let checked = products(tool, target);
            assert!(!checked.is_empty());
            for roll in 0..9999 {
                if let Some(Some(product)) = rolled(tool, target, roll) {
                    assert!(checked.contains(&product), "{tool} makes {product:?}");
                }
            }
        }
    }

    #[test]
    fn a_tool_changes_only_its_own_item() {
        assert_eq!(rolled(22_083, 22_060, 0), Some(Some((22_061, 1))));
        assert_eq!(rolled(22_083, 22_062, 0), None);
        assert!(is_quest_recipe_target("oteryn:item.tibia.i22062"));
        assert_eq!(rolled(16_101, 12_737, 0), None);
        assert_eq!(rolled(20_208, 16_102, 0), None);
        for id in [16_101, 20_208, 22_083] {
            assert!(is_repair_tool(&format!("oteryn:item.tibia.i{id}")));
            assert!(!is_quest_recipe_target(&format!("oteryn:item.tibia.i{id}")));
        }
    }
}
