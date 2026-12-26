//! W19b source rules. Crystal 201189f owns the seed, flower and bush actions.
use crate::item_craft::CookingConversion;
use oteryn_gameplay_content::content::native_gameplay::NativeGameplayState;
use oteryn_gameplay_domain::domain::item_definition::TypedDefinitionRef;

pub const ICE_FLOWER_SEEDS: u32 = 13_844;
pub const EMPTY_POT: u32 = 306;

/// Stable identity for a boot-created world-change object. The upper two bits are
/// distinct from ordinary callback objects and volatile moved/player-grown items.
/// This is an internal map provenance key, never a client-selected handle.
pub fn world_change_item_key(appearance: u16, x: u16, y: u16, z: u8) -> Option<u64> {
    (appearance != 0 && z <= 15).then_some(
        (3_u64 << 62)
            | (u64::from(appearance) << 36)
            | (u64::from(z) << 32)
            | (u64::from(x) << 16)
            | u64::from(y),
    )
}

/// Decode only a canonical world-change provenance key; ordinary callback IDs fail closed.
pub fn world_change_item_source(key: u64) -> Option<(u16, u16, u16, u8)> {
    if (key & !((1_u64 << 52) - 1)) != (3_u64 << 62) {
        return None;
    }
    let appearance = (key >> 36 & 0xffff) as u16;
    (appearance != 0).then_some((
        appearance,
        (key >> 16 & 0xffff) as u16,
        (key & 0xffff) as u16,
        (key >> 32 & 15) as u8,
    ))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DecayStep {
    pub target: u32,
    pub after_ms: i64,
}

/// Exact source durations, never caller-selected. Delays are from the previous deadline.
pub fn decay_steps(item: u32) -> &'static [DecayStep] {
    match item {
        // data/items/items.xml:18237-18242; party_trumpet.lua:3-6.
        6573 => &[DecayStep {
            target: 6572,
            after_ms: 4_000,
        }],
        // data/items/items.xml:11687-11691.
        3700 => &[DecayStep {
            target: 3699,
            after_ms: 300_000,
        }],
        // data/items/items.xml:31744-31747.
        13_843 => &[DecayStep {
            target: 13_842,
            after_ms: 14_400_000,
        }],
        // data/items/items.xml:32372-32384.
        14_031 => &[
            DecayStep {
                target: 14_032,
                after_ms: 72_000_000,
            },
            DecayStep {
                target: 306,
                after_ms: 72_000_000,
            },
        ],
        14_032 => &[DecayStep {
            target: 306,
            after_ms: 72_000_000,
        }],
        // data/items/items.xml:573-578, 613-618.
        324 => &[
            DecayStep {
                target: 330,
                after_ms: 72_000_000,
            },
            DecayStep {
                target: 306,
                after_ms: 72_000_000,
            },
        ],
        330 => &[DecayStep {
            target: 306,
            after_ms: 72_000_000,
        }],
        _ => &[],
    }
}

const WITHER_MS: i64 = 72_000_000;
/// The thirsty second stage of the four older plants.
const LATE_WITHER_MS: i64 = 259_200_000;

/// The next form of a flower pot without water, data/items/items.xml of the source.
/// Target 0 removes the pot: the source gives a withered plant `decayTo` 0.
fn pot_decay(item: u32) -> Option<DecayStep> {
    let (target, after_ms) = match item {
        316 => (324, WITHER_MS),
        321 => (329, WITHER_MS),
        324 => (330, WITHER_MS),
        329 | 330 | 14_032 => (306, WITHER_MS),
        325..=328 | 9071 | 9072 => (0, WITHER_MS),
        331 | 333 | 335 | 337 | 339 | 341 | 343 | 345 | 9069 | 9073 | 9075 | 9077 | 14_030
        | 14_031 => (item + 1, WITHER_MS),
        332 => (325, WITHER_MS),
        334 => (326, WITHER_MS),
        336 => (327, WITHER_MS),
        338 => (328, WITHER_MS),
        340 => (325, LATE_WITHER_MS),
        342 => (326, LATE_WITHER_MS),
        344 => (327, LATE_WITHER_MS),
        346 => (328, LATE_WITHER_MS),
        9070 | 9078 => (9071, WITHER_MS),
        9074 | 9076 => (9072, WITHER_MS),
        _ => return None,
    };
    Some(DecayStep { target, after_ms })
}

/// Every later form of a flower pot that nobody waters. Empty for a pot that lasts.
pub fn pot_decays(item: u32) -> Vec<DecayStep> {
    std::iter::successors(pot_decay(item), |step| pot_decay(step.target)).collect()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SeedTrigger {
    Use,
    AddedToPot,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SeedAction {
    Plant { target: u32 },
    Preserve,
}

/// ice_flower_seeds.lua:3-17; movements/seeds.lua:3-17.
/// Ordinary seeds only trigger on addition to the pot; they have no USE action.
pub fn seed_action(seed: u32, target: u32, trigger: SeedTrigger) -> Option<SeedAction> {
    match (seed, target, trigger) {
        (ICE_FLOWER_SEEDS, EMPTY_POT, _) => Some(SeedAction::Plant { target: 14_031 }),
        (ICE_FLOWER_SEEDS, 14_029, SeedTrigger::Use) => Some(SeedAction::Preserve),
        (647, EMPTY_POT, SeedTrigger::AddedToPot) => Some(SeedAction::Plant { target: 324 }),
        _ => None,
    }
}

/// The secondary operand is the seeds; the source operand is the pot, retaining its slot.
/// Existing consume/transform custody and audit remain the transaction owner.
pub fn seed_conversion(
    native: &NativeGameplayState,
    seeds: &TypedDefinitionRef,
    pot: &TypedDefinitionRef,
) -> Option<CookingConversion> {
    let id = |definition: &TypedDefinitionRef| {
        if definition.family != "Item"
            || native
                .item_policy(&definition.production_key, &definition.revision_ref)
                .is_none()
        {
            return None;
        }
        definition
            .production_key
            .strip_prefix("oteryn:item.tibia.i")?
            .parse::<u32>()
            .ok()
    };
    let SeedAction::Plant { target } = seed_action(id(seeds)?, id(pot)?, SeedTrigger::Use)? else {
        return None;
    };
    let record = native.item_policy_for_source_id(target)?.record();
    Some(CookingConversion {
        recipe: "oteryn:planting.ice-flower".into(),
        outputs: vec![(
            TypedDefinitionRef {
                family: record.production_definition.family.clone(),
                production_key: record.production_definition.production_key.clone(),
                revision_ref: record.production_definition.revision_ref.clone(),
            },
            1,
        )],
    })
}

/// Crystal201189f data/scripts/actions/items/ice_flower_seeds.lua:4-14.
/// The carried seed and the target transition share the existing gathering transaction.
/// Target14029 consumes the seed and awards Preservationist without changing its appearance.
/// Ordinary seed647 is a DROP callback (movements/seeds.lua), so USE never admits it here.
pub fn planting_attempt(seed: u16, target: u16) -> Option<crate::fishing::GatheringAttempt> {
    let after = match (seed, target) {
        (13844, 14029) => 14029,
        (13844, 306) => 14031,
        _ => return None,
    };
    Some(crate::fishing::GatheringAttempt {
        after: Some(after),
        yield_item: None,
        consumes_bait: true,
    })
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MapHarvest {
    pub after: u16,
    pub yield_item: Option<(u16, u16)>,
    pub source_ground: bool,
    pub decay: Option<(u32, i64)>,
    /// Account progress of a yield.
    pub achievement: (&'static str, u32),
    /// Set for an object that also acts on its user.
    pub opening: Option<HarvestOpening>,
}

/// What opening a map object does to its user besides the yield.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct HarvestOpening {
    pub text: &'static str,
    /// Exact life that the user loses.
    pub damage: u32,
    pub effect: u16,
    /// The same Character opens no second one within this time and reads this instead.
    pub rest: (i64, &'static str),
}

/// The empty form of the large seashell 197.
pub const OPENED_SEASHELL: u16 = 198;
const SEASHELL_REST_MS: i64 = 72_000_000;

/// data/scripts/actions/objects/large_seashell.lua: 16 percent pinch the fingers and 48 percent
/// hold one of two pearls, which falls on the tile of the player.
fn seashell(roll: u32) -> MapHarvest {
    let (text, damage, yield_item) = match roll {
        ..=16_000 => ("Ouch! You squeezed your fingers.", 200, None),
        16_001..=64_000 => {
            let pearl = if roll.is_multiple_of(2) { 281 } else { 282 };
            ("You found a beautiful pearl.", 0, Some((pearl, 1)))
        }
        _ => ("Nothing is inside.", 0, None),
    };
    MapHarvest {
        after: OPENED_SEASHELL,
        yield_item,
        source_ground: false,
        decay: Some((197, SEASHELL_REST_MS)),
        achievement: ("oteryn:achievement/shell_seeker", 100),
        opening: Some(HarvestOpening {
            text,
            damage,
            // CONST_ME_BUBBLES
            effect: 26,
            rest: (SEASHELL_REST_MS, "You have already opened a shell today."),
        }),
    }
}

/// Crystal201189f actions/items/blueberry_bush.lua:4-7, ice_flower.lua:4-13.
pub fn map_harvest(source: u16, roll: u32) -> Option<MapHarvest> {
    if !(1..=100_000).contains(&roll) {
        return None;
    }
    Some(match source {
        3699 => MapHarvest {
            after: 3700,
            yield_item: Some((3588, 3)),
            source_ground: true,
            decay: Some((3699, 300_000)),
            achievement: ("oteryn:achievement/bluebarian", 500),
            opening: None,
        },
        197 => seashell(roll),
        13842 => MapHarvest {
            after: 13843,
            yield_item: (roll <= 25_000).then_some((13844, 1)),
            // Game::transformItem starts decay at game.cpp:3144 even without item:decay().
            // The pinned items.xml defines harvested ice flower as 14,400s -> 13842.
            source_ground: false,
            decay: Some((13842, 14_400_000)),
            achievement: ("oteryn:achievement/ice_harvester", 10),
            opening: None,
        },
        _ => return None,
    })
}

/// A flower has one draw for its real physical revision, independent of which player or
/// handle reaches it first. A failed/retried command cannot reroll that same flower.
pub fn map_harvest_roll(
    content: [u8; 32],
    world: [u8; 16],
    channel: [u8; 16],
    placement: &[u8],
    epoch: i64,
    revision: i64,
) -> Option<u32> {
    use sha2::{Digest, Sha256};
    let zone = u64::MAX - u64::MAX % 100_000;
    for counter in 0_u32..32 {
        let hash = Sha256::new()
            .chain_update(b"oteryn:map-harvest:v1")
            .chain_update(content)
            .chain_update(world)
            .chain_update(channel)
            .chain_update(placement)
            .chain_update(epoch.to_be_bytes())
            .chain_update(revision.to_be_bytes())
            .chain_update(counter.to_be_bytes())
            .finalize();
        let draw = u64::from_be_bytes(hash[..8].try_into().ok()?);
        if draw < zone {
            return u32::try_from(draw % 100_000 + 1).ok();
        }
    }
    None
}

/// Every subsequent source XML stage, measured from the previous deadline.
pub fn planting_decays(after: u16) -> Vec<(u32, i64)> {
    decay_steps(u32::from(after))
        .iter()
        .map(|step| (step.target, step.after_ms))
        .collect()
}

/// Crystal201189f dryad_garden.lua:19 and utils_definitions.hpp:109.
/// The source teleports first, then emits CONST_ME_WATERSPLASH at the destination.
pub const DRYAD_GARDEN_EFFECT_ID: u16 = 54;
/// Captured only: Crystal201189f ice_flower_seeds.lua:6,13 uses CONST_ME_POFF.
pub const SEED_POFF_EFFECT_ID: u16 = 3;

/// Crystal ice_flower_seeds.lua:13: POFF belongs to the physical pot position.
/// An inventory position is not a world tile and therefore emits no world effect.
pub fn seed_effects(ground: Option<crate::novelty_items::GroundEffect>) -> serde_json::Value {
    let mut effects = serde_json::json!({
        "kind": "transform", "source_item_id": ICE_FLOWER_SEEDS,
        "donor": "crystal:201189f871d23597b82caf88fd611454a2ddefb8:data/scripts/actions/items/ice_flower_seeds.lua",
        "cues": if ground.is_some() {
            vec![serde_json::json!({"binding": "appearance:effect/poff", "effect_id": SEED_POFF_EFFECT_ID})]
        } else { Vec::new() },
        "private_speech": false, "require_head": false, "require_player_target": false,
        "achievement_progress": [],
    });
    if let Some(ground) = ground {
        effects["ground"] = serde_json::json!(ground);
    }
    effects
}

/// Crystal ice_flower_seeds.lua:4-8: the full plant remains and the account grants once.
pub fn preservation_effects(
    ground: Option<crate::novelty_items::GroundEffect>,
) -> serde_json::Value {
    let mut effects = seed_effects(ground);
    effects["achievement"] = serde_json::json!("oteryn:achievement/preservationist");
    effects
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn worldchg_thawing_stable_source_key_excludes_ordinary_and_noncanonical_ids()
    -> Result<(), &'static str> {
        let key = world_change_item_key(13842, 32255, 31079, 5).ok_or("source key")?;
        assert_eq!(
            world_change_item_source(key),
            Some((13842, 32255, 31079, 5))
        );
        assert_eq!(world_change_item_key(13842, 32255, 31079, 5), Some(key));
        assert_eq!(world_change_item_source((1_u64 << 63) | 1), None);
        assert_eq!(world_change_item_source(1), None);
        assert_eq!(world_change_item_source(key | (1_u64 << 60)), None);
        assert_eq!(world_change_item_key(13842, 32255, 31079, 16), None);
        assert_eq!(world_change_item_key(0, 32255, 31079, 5), None);
        Ok(())
    }

    #[test]
    fn event_planting_use_and_add_item_have_distinct_source_actions() {
        assert_eq!(
            seed_action(13_844, 306, SeedTrigger::Use),
            Some(SeedAction::Plant { target: 14_031 })
        );
        assert_eq!(
            seed_action(13_844, 306, SeedTrigger::AddedToPot),
            Some(SeedAction::Plant { target: 14_031 })
        );
        assert_eq!(
            seed_action(647, 306, SeedTrigger::AddedToPot),
            Some(SeedAction::Plant { target: 324 })
        );
        assert_eq!(seed_action(647, 306, SeedTrigger::Use), None);
        assert_eq!(
            seed_action(13_844, 14_029, SeedTrigger::Use),
            Some(SeedAction::Preserve)
        );
        assert_eq!(seed_action(13_844, 14_029, SeedTrigger::AddedToPot), None);
        for (seed, target) in [(1, 306), (13_844, 1), (647, 14_029), (13_844, 14_031)] {
            assert_eq!(seed_action(seed, target, SeedTrigger::Use), None);
        }
    }

    #[test]
    fn event_planting_ice_flower_has_exact_twenty_five_percent_boundary() {
        assert_eq!(
            (1..=100_000)
                .filter(|roll| map_harvest(13_842, *roll)
                    .is_some_and(|harvest| harvest.yield_item.is_some()))
                .count(),
            25_000
        );
        assert_eq!(
            map_harvest(13_842, 25_000).and_then(|harvest| harvest.yield_item),
            Some((13_844, 1))
        );
        assert_eq!(
            map_harvest(13_842, 25_001).and_then(|harvest| harvest.yield_item),
            None
        );
        for roll in [0, 100_001, u32::MAX] {
            assert_eq!(map_harvest(13_842, roll), None);
        }
        assert_eq!(map_harvest(13_843, 1), None);
        assert_eq!(map_harvest(3700, 1), None);
        assert_eq!(
            map_harvest(3699, 1),
            Some(MapHarvest {
                after: 3700,
                yield_item: Some((3588, 3)),
                source_ground: true,
                decay: Some((3699, 300_000)),
                achievement: ("oteryn:achievement/bluebarian", 500),
                opening: None,
            })
        );
    }

    #[test]
    fn a_large_seashell_pinches_or_holds_a_pearl_or_is_empty() {
        let (mut pinched, mut pearls, mut empty) = (0, [0, 0], 0);
        for shell in (1..=100_000).filter_map(|roll| map_harvest(197, roll)) {
            assert_eq!((shell.after, shell.decay), (198, Some((197, 72_000_000))));
            assert!(!shell.source_ground);
            let opening = shell.opening.map(|opening| (opening.text, opening.damage));
            match shell.yield_item {
                Some((pearl, 1)) => {
                    assert_eq!(opening, Some(("You found a beautiful pearl.", 0)));
                    pearls[usize::from(pearl - 281)] += 1;
                }
                Some(other) => assert_eq!(other, (281, 1)),
                None if opening == Some(("Ouch! You squeezed your fingers.", 200)) => pinched += 1,
                None => {
                    assert_eq!(opening, Some(("Nothing is inside.", 0)));
                    empty += 1;
                }
            }
        }
        assert_eq!((pinched, pearls, empty), (16_000, [24_000, 24_000], 36_000));
        assert_eq!(map_harvest(198, 1), None);
    }

    #[test]
    fn event_planting_decay_is_source_timed_and_restores_empty_pot() {
        assert_eq!(
            decay_steps(14_031),
            [
                DecayStep {
                    target: 14_032,
                    after_ms: 72_000_000
                },
                DecayStep {
                    target: 306,
                    after_ms: 72_000_000
                },
            ]
        );
        assert_eq!(
            decay_steps(3700),
            [DecayStep {
                target: 3699,
                after_ms: 300_000
            }]
        );
        assert_eq!(
            decay_steps(13_843),
            [DecayStep {
                target: 13_842,
                after_ms: 14_400_000
            }]
        );
        assert!(decay_steps(306).is_empty());
        assert!(decay_steps(14_029).is_empty());
    }

    #[test]
    fn a_dry_pot_passes_every_form_until_it_is_empty_or_gone() {
        let forms = |item| {
            pot_decays(item)
                .iter()
                .map(|step| step.target)
                .collect::<Vec<_>>()
        };
        for item in [324, 330, 14_031, 14_032] {
            assert_eq!(pot_decays(item), decay_steps(item));
        }
        assert_eq!(forms(316), [324, 330, 306]);
        assert_eq!(forms(321), [329, 306]);
        assert_eq!(forms(14_030), [14_031, 14_032, 306]);
        assert_eq!(forms(331), [332, 325, 0]);
        assert_eq!(forms(9073), [9074, 9072, 0]);
        assert_eq!(
            pot_decays(345)
                .iter()
                .map(|step| step.after_ms)
                .collect::<Vec<_>>(),
            [WITHER_MS, LATE_WITHER_MS, WITHER_MS]
        );
        for lasting in [306, 14_029, 14_033, 14_038] {
            assert!(pot_decays(lasting).is_empty());
        }
    }

    #[test]
    fn event_planting_captures_exact_effect_metadata_without_queueing() {
        let ground = crate::novelty_items::GroundEffect {
            x: 10,
            y: 20,
            floor: 7,
        };
        let effects = seed_effects(Some(ground));
        assert_eq!(effects["source_item_id"], 13844);
        assert_eq!(
            effects["cues"],
            serde_json::json!([{"binding":"appearance:effect/poff","effect_id":3}])
        );
        assert_eq!(
            effects["donor"],
            "crystal:201189f871d23597b82caf88fd611454a2ddefb8:data/scripts/actions/items/ice_flower_seeds.lua"
        );
        assert_eq!(seed_effects(None)["cues"], serde_json::json!([]));
        assert_eq!(
            preservation_effects(None)["achievement"],
            "oteryn:achievement/preservationist"
        );
        assert_eq!(DRYAD_GARDEN_EFFECT_ID, 54);
    }
}
