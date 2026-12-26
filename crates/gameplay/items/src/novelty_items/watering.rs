//! Crystal data/scripts/actions/tools/watering_can.lua: the can waters one flower pot.
//!
//! The pot is the source of the receipt and is replaced; the can stays. One roll per command
//! decides, so a replay returns the first result. A pot that needs no water writes nothing.
use super::item_uses::{Cue, effects, output};
use super::{
    AchievementProgress, GroundEffect, NativeGameplayState, NoveltyKind, NoveltyPlan,
    TypedDefinitionRef,
};

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Lines<'a> {
    plants: [Plant; 6],
    empty: &'a str,
    grown: &'a str,
    watered: &'a str,
    no_water: &'a str,
    recovered: &'a str,
}

#[allow(
    clippy::expect_used,
    reason = "invalid embedded text is a build defect"
)]
static LINES: std::sync::LazyLock<Lines<'static>> = std::sync::LazyLock::new(|| {
    let source = include_str!("../../../../../content/items/watering.json");
    assert!(source.trim_start().starts_with('{'));
    serde_json::from_str(source).expect("invalid watering text")
});

#[test]
fn embedded_watering_loads() {
    std::sync::LazyLock::force(&LINES);
}

oteryn_gameplay_domain::content_profile!(include_str!("../../../../../content/items/watering-pots.json"),
    watering_can: Key,
    watering_recipe: Key,
    advance_percent: u64,
    seed_pot: u32,
    empty_pot: u32,
    watered_seed: u32,
    dry_seed: u32,
    seedling_pot: u32,
    thirsty_seedling: u32,
    winter_done: u32,
    winter_watered: u32,
    winter_thirsty: u32,
    winter_withered: u32,
);

pub const WATERING_CAN: &str = PROFILE.watering_can;
pub const WATERING_RECIPE: &str = PROFILE.watering_recipe;

const DONOR: &str = "data/scripts/actions/tools/watering_can.lua:48-150";
const LOSE_ENERGY: Cue = ("canary.appearance:effect/loseenergy", 2);
const ADVANCE_DRAW: u8 = 5;
const PLANT_DRAW: u8 = 6;
const ADVANCE_PERCENT: u64 = PROFILE.advance_percent;

const SEED_POT: u32 = PROFILE.seed_pot;
const EMPTY_POT: u32 = PROFILE.empty_pot;
const WATERED_SEED: u32 = PROFILE.watered_seed;
const DRY_SEED: u32 = PROFILE.dry_seed;
const SEEDLING_POT: u32 = PROFILE.seedling_pot;
const THIRSTY_SEEDLING: u32 = PROFILE.thirsty_seedling;
const WINTER_DONE: u32 = PROFILE.winter_done;
const WINTER_WATERED: u32 = PROFILE.winter_watered;
const WINTER_THIRSTY: u32 = PROFILE.winter_thirsty;
const WINTER_WITHERED: u32 = PROFILE.winter_withered;

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Plant {
    /// Growing and thirsty form of both stages.
    stages: [(u32, u32); 2],
    done: u32,
    withered: u32,
}

static PLANTS: std::sync::LazyLock<&[Plant; 6]> = std::sync::LazyLock::new(|| &LINES.plants);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Watered {
    /// Only the text; the pot stays as it is.
    Text(&'static str),
    Pot {
        after: u32,
        text: &'static str,
        done: bool,
    },
}

fn pot(after: u32, text: &'static str) -> Watered {
    Watered::Pot {
        after,
        text,
        done: false,
    }
}

/// What the can does to the pot `id`. `advance` is the roll of 25 percent and `seedling` the
/// plant that a seed pot becomes. None for anything that is no flower pot.
fn water(id: u32, advance: bool, seedling: usize) -> Option<Watered> {
    let seedling = PLANTS.get(seedling)?.stages[0].0;
    let grow = |after, fail| {
        if advance {
            pot(after, LINES.grown)
        } else {
            pot(fail, LINES.watered)
        }
    };
    Some(match id {
        EMPTY_POT => Watered::Text(LINES.empty),
        SEED_POT if advance => pot(seedling, LINES.grown),
        SEED_POT => pot(WATERED_SEED, LINES.no_water),
        WATERED_SEED | WINTER_DONE | WINTER_WATERED => Watered::Text(LINES.no_water),
        DRY_SEED => grow(SEEDLING_POT, SEED_POT),
        SEEDLING_POT => grow(seedling, WATERED_SEED),
        THIRSTY_SEEDLING => grow(seedling, SEED_POT),
        WINTER_THIRSTY if advance => Watered::Pot {
            after: WINTER_DONE,
            text: LINES.grown,
            done: true,
        },
        WINTER_THIRSTY => pot(WINTER_WATERED, LINES.watered),
        WINTER_WITHERED => pot(WINTER_WATERED, LINES.recovered),
        _ => PLANTS.iter().find_map(|plant| {
            let [first, second] = plant.stages;
            if id == plant.done || id == first.0 || id == second.0 {
                Some(Watered::Text(LINES.no_water))
            } else if id == plant.withered {
                Some(pot(first.0, LINES.recovered))
            } else if id == first.1 {
                Some(grow(second.0, first.0))
            } else if id == second.1 {
                Some(if advance {
                    Watered::Pot {
                        after: plant.done,
                        text: LINES.grown,
                        done: true,
                    }
                } else {
                    pot(second.0, LINES.watered)
                })
            } else {
                None
            }
        })?,
    })
}

fn id(definition: &TypedDefinitionRef) -> Option<u32> {
    definition
        .production_key
        .strip_prefix("oteryn:item.tibia.i")?
        .parse()
        .ok()
}

/// Whether the can may be used on this item.
pub fn is_flower_pot(key: &str) -> bool {
    key.strip_prefix("oteryn:item.tibia.i")
        .and_then(|id| id.parse().ok())
        .is_some_and(|id| water(id, false, 0).is_some())
}

#[derive(Debug)]
pub enum WateringPlan {
    /// The pot needs no water: only this text.
    Refused(&'static str),
    Change(NoveltyPlan),
}

/// The use of the can on one pot. None when the pot, or a pot it can become, has no native
/// definition: then nothing is spent. Both results are checked before the roll counts.
pub fn plan_watering(
    native: &NativeGameplayState,
    target: &TypedDefinitionRef,
    ground: Option<GroundEffect>,
    mut draw: impl FnMut(u8, u64) -> Option<u64>,
) -> Option<WateringPlan> {
    let target = id(target)?;
    let advance = draw(ADVANCE_DRAW, 100)? < ADVANCE_PERCENT;
    let seedling = usize::try_from(draw(PLANT_DRAW, PLANTS.len() as u64)?).ok()?;
    for advance in [false, true] {
        for seedling in 0..PLANTS.len() {
            if let Watered::Pot { after, .. } = water(target, advance, seedling)? {
                output(native, (after, 1))?;
            }
        }
    }
    let (after, text, done) = match water(target, advance, seedling)? {
        Watered::Text(text) => return Some(WateringPlan::Refused(text)),
        Watered::Pot { after, text, done } => (after, text, done),
    };
    // A carried pot has no tile, so the donor's effect at its place shows nowhere.
    let cue = ground.is_some().then_some(LOSE_ENERGY);
    let mut effects = effects(NoveltyKind::Transform, 650, DONOR, ground, cue);
    effects.speech = Some(text.into());
    if done {
        effects.achievement_progress = vec![AchievementProgress {
            key: "oteryn:achievement/green_thumb".into(),
            target: 100,
        }];
    }
    Some(WateringPlan::Change(NoveltyPlan {
        recipe: WATERING_RECIPE.into(),
        outputs: vec![output(native, (after, 1))?],
        consume_source: true,
        effects: serde_json::to_value(effects).ok()?,
    }))
}

#[cfg(test)]
const EMPTY_TEXT: &str = "You should plant some seeds first.";
#[cfg(test)]
const GROWN_TEXT: &str = "Your plant has grown to the next stage!";
#[cfg(test)]
const WATERED_TEXT: &str = "You watered your plant.";
#[cfg(test)]
const NO_WATER_TEXT: &str = "Your plant doesn't need water.";
#[cfg(test)]
const RECOVERED_TEXT: &str = "You finally remembered to water your plant and it recovered.";

#[cfg(test)]
mod tests {
    use super::*;
    use crate::event_planting::pot_decays;

    #[test]
    fn a_plant_grows_from_the_seed_pot_to_its_last_form() {
        for (index, plant) in PLANTS.iter().enumerate() {
            let [first, second] = plant.stages;
            for seed in [SEED_POT, 329, 330] {
                assert_eq!(water(seed, true, index), Some(pot(first.0, GROWN_TEXT)));
            }
            assert_eq!(water(first.1, true, 0), Some(pot(second.0, GROWN_TEXT)));
            assert_eq!(
                water(second.1, true, 0),
                Some(Watered::Pot {
                    after: plant.done,
                    text: GROWN_TEXT,
                    done: true
                })
            );
            assert_eq!(water(first.1, false, 0), Some(pot(first.0, WATERED_TEXT)));
            assert_eq!(water(second.1, false, 0), Some(pot(second.0, WATERED_TEXT)));
            assert_eq!(
                water(plant.withered, false, 0),
                Some(pot(first.0, RECOVERED_TEXT))
            );
            for wet in [first.0, second.0, plant.done] {
                assert_eq!(water(wet, true, 0), Some(Watered::Text(NO_WATER_TEXT)));
            }
        }
    }

    #[test]
    fn seed_pots_and_the_winterblossom_follow_the_source() {
        assert_eq!(water(306, true, 0), Some(Watered::Text(EMPTY_TEXT)));
        assert_eq!(water(SEED_POT, false, 0), Some(pot(321, NO_WATER_TEXT)));
        assert_eq!(water(324, true, 0), Some(pot(329, GROWN_TEXT)));
        assert_eq!(water(324, false, 0), Some(pot(SEED_POT, WATERED_TEXT)));
        assert_eq!(water(329, false, 0), Some(pot(321, WATERED_TEXT)));
        assert_eq!(water(330, false, 0), Some(pot(SEED_POT, WATERED_TEXT)));
        assert_eq!(water(14_031, false, 0), Some(pot(14_030, WATERED_TEXT)));
        assert_eq!(
            water(14_031, true, 0),
            Some(Watered::Pot {
                after: 14_029,
                text: GROWN_TEXT,
                done: true
            })
        );
        assert_eq!(water(14_032, true, 0), Some(pot(14_030, RECOVERED_TEXT)));
        for other in [0, 305, 650, 13_844, 14_039] {
            assert_eq!(water(other, true, 0), None);
        }
    }

    #[test]
    fn every_unfinished_result_dries_out_and_only_a_finished_plant_lasts() {
        for target in (300..15_000).filter(|id| water(*id, false, 0).is_some()) {
            for advance in [false, true] {
                for seedling in 0..PLANTS.len() {
                    if let Some(Watered::Pot { after, done, .. }) = water(target, advance, seedling)
                    {
                        assert_eq!(
                            pot_decays(after).is_empty(),
                            done,
                            "{target} becomes {after}"
                        );
                    }
                }
            }
        }
    }
}
