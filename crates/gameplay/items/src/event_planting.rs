//! W19b source rules. Crystal 201189f owns the seed, flower and bush actions.
oteryn_gameplay_domain::content_profile!(include_str!("../../../../content/items/planting-tools.json"),
    ice_flower_seeds: u32,
    empty_pot: u32,
    wither_ms: i64,
    late_wither_ms: i64,
    opened_seashell: u16,
    dryad_garden_effect_id: u16,
    seed_poff_effect_id: u16,
);

#[test]
fn loads_planting_tools() -> Result<(), serde_json::Error> {
    let json: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../content/items/planting-tools.json"
    ))?;
    assert_eq!(
        json,
        serde_json::json!({
            "ice_flower_seeds": PROFILE.ice_flower_seeds,
            "empty_pot": PROFILE.empty_pot,
            "wither_ms": PROFILE.wither_ms,
            "late_wither_ms": PROFILE.late_wither_ms,
            "opened_seashell": PROFILE.opened_seashell,
            "dryad_garden_effect_id": PROFILE.dryad_garden_effect_id,
            "seed_poff_effect_id": PROFILE.seed_poff_effect_id,
        })
    );
    Ok(())
}

use crate::item_craft::CookingConversion;
use oteryn_gameplay_content::content::native_gameplay::NativeGameplayState;
use oteryn_gameplay_domain::domain::item_definition::TypedDefinitionRef;

pub const ICE_FLOWER_SEEDS: u32 = PROFILE.ice_flower_seeds;
pub const EMPTY_POT: u32 = PROFILE.empty_pot;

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

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DecayStep {
    pub target: u32,
    pub after_ms: i64,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Planting<'a> {
    decay: Vec<(u32, Vec<DecayStep>)>,
    pots: Vec<(u32, DecayStep)>,
    ordinary_seed: u32,
    ordinary_plant: u32,
    ice_plant: u16,
    preserve: u16,
    preservationist: &'a str,
    shell: u16,
    even_pearl: u16,
    odd_pearl: u16,
    bubbles: u16,
    bush: u16,
    picked_bush: u16,
    berry: u16,
    berries: u16,
    flower: u16,
    picked_flower: u16,
    pinch: u32,
    pearl: u32,
    damage: u32,
    shell_total: u32,
    berry_total: u32,
    flower_total: u32,
    seed_chance: u32,
    rest_ms: i64,
    ouch: &'a str,
    found: &'a str,
    empty: &'a str,
    shell_key: &'a str,
    rest: &'a str,
    berry_key: &'a str,
    flower_key: &'a str,
}

// Invalid embedded content is a build defect. Never use a partial catalogue.
#[allow(clippy::expect_used)]
static PLANTING: std::sync::LazyLock<Planting<'static>> = std::sync::LazyLock::new(|| {
    let mut data: Planting =
        serde_json::from_str(include_str!("../../../../content/items/planting.json"))
            .expect("invalid planting content");
    data.decay.sort_unstable_by_key(|row| row.0);
    data.pots.sort_unstable_by_key(|row| row.0);
    assert!(
        data.pinch <= data.pearl
            && data.pearl <= 100_000
            && data.seed_chance <= 100_000
            && data.rest_ms > 0
            && data
                .decay
                .iter()
                .all(|(_, steps)| !steps.is_empty() && steps.iter().all(|s| s.after_ms > 0))
            && data.pots.iter().all(|(_, step)| step.after_ms > 0)
            && data.decay.windows(2).all(|rows| rows[0].0 < rows[1].0)
            && data.pots.windows(2).all(|rows| rows[0].0 < rows[1].0)
    );
    // A cycle would make the dry-pot iterator unbounded.
    for (start, _) in &data.pots {
        let mut item = *start;
        for _ in 0..data.pots.len() {
            let Ok(index) = data.pots.binary_search_by_key(&item, |row| row.0) else {
                break;
            };
            item = data.pots[index].1.target;
        }
        assert!(data.pots.binary_search_by_key(&item, |row| row.0).is_err());
    }
    for item in [data.picked_bush, data.picked_flower] {
        assert!(data.decay.iter().any(|row| row.0 == u32::from(item)));
    }
    data
});

#[test]
fn loads_planting() {
    std::sync::LazyLock::force(&PLANTING);
}

/// Exact source durations, measured from the previous deadline.
pub fn decay_steps(item: u32) -> &'static [DecayStep] {
    let rows = &PLANTING.decay;
    rows.binary_search_by_key(&item, |row| row.0)
        .map(|i| rows[i].1.as_slice())
        .unwrap_or_default()
}

#[cfg(test)]
const WITHER_MS: i64 = PROFILE.wither_ms;
#[cfg(test)]
const LATE_WITHER_MS: i64 = PROFILE.late_wither_ms;

/// Target zero removes a withered plant.
fn pot_decay(item: u32) -> Option<DecayStep> {
    let rows = &PLANTING.pots;
    Some(rows[rows.binary_search_by_key(&item, |row| row.0).ok()?].1)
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
        (ICE_FLOWER_SEEDS, EMPTY_POT, _) => Some(SeedAction::Plant {
            target: u32::from(PLANTING.ice_plant),
        }),
        (ICE_FLOWER_SEEDS, id, SeedTrigger::Use) if id == u32::from(PLANTING.preserve) => {
            Some(SeedAction::Preserve)
        }
        (id, EMPTY_POT, SeedTrigger::AddedToPot) if id == PLANTING.ordinary_seed => {
            Some(SeedAction::Plant {
                target: PLANTING.ordinary_plant,
            })
        }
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
    let after = match seed_action(u32::from(seed), u32::from(target), SeedTrigger::Use)? {
        SeedAction::Preserve => target,
        SeedAction::Plant { target } => u16::try_from(target).ok()?,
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
pub const OPENED_SEASHELL: u16 = PROFILE.opened_seashell;

/// data/scripts/actions/objects/large_seashell.lua: 16 percent pinch the fingers and 48 percent
/// hold one of two pearls, which falls on the tile of the player.
fn seashell(roll: u32) -> MapHarvest {
    let data = &*PLANTING;
    let (text, damage, yield_item) = if roll <= data.pinch {
        (data.ouch, data.damage, None)
    } else if roll <= data.pearl {
        let pearl = if roll.is_multiple_of(2) {
            data.even_pearl
        } else {
            data.odd_pearl
        };
        (data.found, 0, Some((pearl, 1)))
    } else {
        (data.empty, 0, None)
    };
    MapHarvest {
        after: OPENED_SEASHELL,
        yield_item,
        source_ground: false,
        decay: Some((u32::from(data.shell), data.rest_ms)),
        achievement: (data.shell_key, data.shell_total),
        opening: Some(HarvestOpening {
            text,
            damage,
            // CONST_ME_BUBBLES
            effect: data.bubbles,
            rest: (data.rest_ms, data.rest),
        }),
    }
}

/// Crystal201189f actions/items/blueberry_bush.lua:4-7, ice_flower.lua:4-13.
pub fn map_harvest(source: u16, roll: u32) -> Option<MapHarvest> {
    if !(1..=100_000).contains(&roll) {
        return None;
    }
    let data = &*PLANTING;
    if source == data.shell {
        return Some(seashell(roll));
    }
    let (after, yield_item, source_ground, achievement) = if source == data.bush {
        (
            data.picked_bush,
            Some((data.berry, data.berries)),
            true,
            (data.berry_key, data.berry_total),
        )
    } else if source == data.flower {
        (
            data.picked_flower,
            (roll <= data.seed_chance).then_some((u16::try_from(ICE_FLOWER_SEEDS).ok()?, 1)),
            false,
            (data.flower_key, data.flower_total),
        )
    } else {
        return None;
    };
    let step = decay_steps(u32::from(after)).first()?;
    Some(MapHarvest {
        after,
        yield_item,
        source_ground,
        decay: Some((step.target, step.after_ms)),
        achievement,
        opening: None,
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
pub const DRYAD_GARDEN_EFFECT_ID: u16 = PROFILE.dryad_garden_effect_id;
/// Captured only: Crystal201189f ice_flower_seeds.lua:6,13 uses CONST_ME_POFF.
pub const SEED_POFF_EFFECT_ID: u16 = PROFILE.seed_poff_effect_id;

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
    effects["achievement"] = serde_json::json!(PLANTING.preservationist);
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
