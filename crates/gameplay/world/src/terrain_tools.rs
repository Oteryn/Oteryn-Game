//! Durable, content-qualified terrain-tool transformations.
//!
//! The network owner resolves the carried tool and map placement before calling this module.
//! This module deliberately has no numeric fallback: only catalogue entries admitted by the
//! active content generation can produce a write plan.

use std::time::Duration;

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Catalogue<'a> {
    mage: &'a str,
    #[serde(rename = "source")]
    _source: &'a str,
    tools: Vec<(&'a str, TerrainTool)>,
    multitools: Vec<(&'a str, Vec<TerrainTool>)>,
    bindings: Vec<TerrainToolBinding>,
    energy_altar: TerrainToolBinding,
    voice_servant_homes: [(i32, i32, i16); 25],
    voice_mage_homes: [(i32, i32, i16); 3],
    servants: [&'a str; 3],
}

// A malformed embedded catalogue is a build defect.
#[allow(clippy::expect_used)]
static CATALOGUE: std::sync::LazyLock<Catalogue<'static>> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../content/interactions/terrain-tools.json"
    ))
    .expect("invalid embedded terrain-tools catalogue")
});

/// A tool identity from the pinned item catalogue.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize)]
pub enum TerrainTool {
    ElementalSoil(u16),
    Shovel,
    Pick,
    Machete,
    Scythe,
    Sickle,
    Crowbar,
    SlimeGobbler,
}

impl TerrainTool {
    /// Resolve the Crystal-compatible tool from its qualified Oteryn production key.
    pub fn from_production_key(key: &str) -> Option<Self> {
        // Crystal 201189f8 data-global/scripts/lib/register_actions.lua:884-943 and
        // :1035-1045; data/scripts/actions/tools/sickle.lua:4-7.
        CATALOGUE
            .tools
            .iter()
            .find_map(|&(id, tool)| (id == key).then_some(tool))
    }
}

/// One admitted state in a transform/regrowth chain.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DecayStep {
    pub state: u32,
    pub after: Duration,
}

/// Qualified mapping. A nonempty `yield_item` requires the owner to mint atomically with the
/// first state change or refuse the request. Each decay step requires a durable deadline.
#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TerrainToolBinding {
    pub tool: TerrainTool,
    pub target: u32,
    pub required_action: Option<u16>,
    pub transformed: u32,
    pub yield_item: Option<u32>,
    pub decay: Vec<DecayStep>,
}

/// A fully resolved write request for the durable owner.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TerrainTransformPlan<'a> {
    pub binding: &'a TerrainToolBinding,
    pub first_deadline_unix_ms: Option<i64>,
}

/// Fail-closed item-use dispatch. The caller must additionally prove current carried custody and
/// target revision; this function proves the tool/target pair and computes the durable deadline.
pub fn dispatch<'a>(
    catalogue: &'a [TerrainToolBinding],
    tool_key: &str,
    target_state: u32,
    target_action: Option<u16>,
    committed_at_unix_ms: i64,
) -> Option<TerrainTransformPlan<'a>> {
    let tool = TerrainTool::from_production_key(tool_key)?;
    // Crystal's Secret Agent scripts try these actions in source order.
    let tools = CATALOGUE
        .multitools
        .iter()
        .find(|(key, _)| *key == tool_key)
        .map_or(std::slice::from_ref(&tool), |(_, tools)| tools.as_slice());
    let binding = tools.iter().find_map(|tool| {
        catalogue.iter().find(|binding| {
            binding.tool == *tool
                && binding.target == target_state
                && binding.required_action == target_action
        })
    })?;
    let first_deadline_unix_ms = binding.decay.first().and_then(|step| {
        i64::try_from(step.after.as_millis())
            .ok()
            .and_then(|delay| committed_at_unix_ms.checked_add(delay))
    });
    if !binding.decay.is_empty() && first_deadline_unix_ms.is_none() {
        return None;
    }
    Some(TerrainTransformPlan {
        binding,
        first_deadline_unix_ms,
    })
}

oteryn_gameplay_world_change::content_constants! {
    "../../../../content/interactions/sand-digging.json",
    sand: u32,
    scarab_coin: u32,
    marked_action: u16,
    hole_rolls: [u32; 2],
    coin_roll: u32,
    scarab_rolls: [u32; 2],
}

/// Desert sand, the only ground a shovel searches.
pub const SAND: u32 = FACTS.sand;
/// The coin that lies under it.
pub const SCARAB_COIN: u32 = FACTS.scarab_coin;
/// The tile action of the marked digging places.
pub const MARKED_SAND_ACTION: u16 = FACTS.marked_action;

/// What one shovel use on sand finds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SandDig {
    /// A marked place opens to the hole of the ordinary shovel binding.
    Hole,
    Coin,
    Scarab,
    Nothing,
}

/// Crystal 201189f8 data-global/scripts/lib/register_actions.lua:425-436. One roll of 1..=100
/// is tested in this order, so a marked place never yields the coin.
pub fn dig_sand(roll: u32, target_action: Option<u16>) -> SandDig {
    const HOLE_FIRST: u32 = FACTS.hole_rolls[0];
    const HOLE_LAST: u32 = FACTS.hole_rolls[1];
    const COIN: u32 = FACTS.coin_roll;
    const SCARAB_FIRST: u32 = FACTS.scarab_rolls[0];
    const SCARAB_LAST: u32 = FACTS.scarab_rolls[1];
    match roll {
        HOLE_FIRST..=HOLE_LAST if target_action == Some(MARKED_SAND_ACTION) => SandDig::Hole,
        COIN => SandDig::Coin,
        SCARAB_FIRST..=SCARAB_LAST => SandDig::Scarab,
        _ => SandDig::Nothing,
    }
}

/// The sand itself stays as it is when the coin is found.
pub fn sand_coin_binding() -> TerrainToolBinding {
    TerrainToolBinding {
        tool: TerrainTool::Shovel,
        target: SAND,
        required_action: None,
        transformed: SAND,
        yield_item: Some(SCARAB_COIN),
        decay: Vec::new(),
    }
}

/// Every carried item that Crystal routes through `onUseShovel`.
pub fn is_shovel(tool_key: &str) -> bool {
    TerrainTool::from_production_key(tool_key) == Some(TerrainTool::Shovel)
        || CATALOGUE
            .multitools
            .iter()
            .any(|(key, tools)| *key == tool_key && tools.contains(&TerrainTool::Shovel))
}

/// Bounded mappings. Digging and jungle grass are backed by Canary register_actions.lua at
/// 47dfd51f and the pinned items.xml. Harvest plans are staged: the runtime must refuse them
/// until their yield has an audited mint owner. The sickle plan is Crystal 201189f8
/// sickle.lua:12-15 (5463 to 5462, 5466 created on the target tile) with items.xml:14996-15027
/// regrowth. Crystal data-crystal/scripts/lib/register_actions.lua:448-452 delegates
/// crowbar cask row at register_actions.lua:946-954 transforms for three minutes.
pub fn crystal_core_bindings() -> Vec<TerrainToolBinding> {
    let mut bindings = CATALOGUE.bindings.clone();
    bindings.extend(
        oteryn_gameplay_items::elemental_soil::CHARGES.map(|(soil, before, after)| {
            TerrainToolBinding {
                tool: TerrainTool::ElementalSoil(soil),
                target: u32::from(before),
                required_action: None,
                transformed: u32::from(after),
                yield_item: None,
                decay: vec![DecayStep {
                    state: u32::from(before),
                    after: Duration::from_secs(120),
                }],
            }
        }),
    );
    // Crystal soils1.lua: energy adds a field; it neither replaces nor decays the altar.
    bindings.push(CATALOGUE.energy_altar.clone());
    bindings
}

/// Crystal their_masters_voice.lua:9-41,43-49,59-83 (SHA256
/// 9024836cf5c3cf570067c58383e9c4bd548b409d8650029d02ed91e36b5d746a).
/// These are source home positions, in carrier floor coordinates. The existing
/// World spawn projection supplies deterministic World/encounter/wave draws.
pub static VOICE_SERVANT_HOMES: std::sync::LazyLock<[(i32, i32, i16); 25]> =
    std::sync::LazyLock::new(|| CATALOGUE.voice_servant_homes);
pub static VOICE_MAGE_HOMES: std::sync::LazyLock<[(i32, i32, i16); 3]> =
    std::sync::LazyLock::new(|| CATALOGUE.voice_mage_homes);

/// Resolve an owned native home slot, never the creature's roaming death position.
pub fn voice_servant_ordinal(home: (i32, i32, i16)) -> Option<u8> {
    VOICE_SERVANT_HOMES
        .iter()
        .position(|&p| p == home)
        .and_then(|ordinal| u8::try_from(ordinal).ok())
}

pub type VoiceSpawn = (&'static str, (i32, i32, i16));

/// Source one independent 1..100 draw per slot: 10% diamond, 30% golden, 60% iron.
/// Slot and wave generation remain attached to the resulting native spawn cohort.
pub fn voice_servants(mut draw: impl FnMut(u8) -> u64) -> [VoiceSpawn; 25] {
    std::array::from_fn(|ordinal| {
        let roll = ((u128::from(draw(ordinal as u8)) * 100) >> 64) as u8;
        let creature = match roll {
            0..=9 => CATALOGUE.servants[0],
            10..=39 => CATALOGUE.servants[1],
            _ => CATALOGUE.servants[2],
        };
        (creature, VOICE_SERVANT_HOMES[ordinal])
    })
}

/// This quest's three source choices exclude the independent legacy startup spawn.
pub fn voice_mage(draw: u64) -> VoiceSpawn {
    let ordinal = ((u128::from(draw) * 3) >> 64) as usize;
    (CATALOGUE.mage, VOICE_MAGE_HOMES[ordinal])
}

#[cfg(test)]
#[test]
fn terrain_tool_catalogue_invariants() {
    assert_eq!(CATALOGUE.tools.len(), 16);
    assert_eq!(CATALOGUE.multitools.len(), 3);
    assert_eq!(CATALOGUE.bindings.len(), 27);
    assert_eq!(CATALOGUE.voice_servant_homes.len(), 25);
    assert_eq!(CATALOGUE.voice_mage_homes.len(), 3);
    assert_eq!(CATALOGUE.servants.len(), 3);
    assert!(
        CATALOGUE
            .tools
            .iter()
            .enumerate()
            .all(|(i, (key, _))| CATALOGUE.tools[..i].iter().all(|(other, _)| other != key))
    );
    assert!(CATALOGUE.bindings.iter().enumerate().all(|(i, b)| {
        CATALOGUE.bindings[..i]
            .iter()
            .all(|a| (a.tool, a.target, a.required_action) != (b.tool, b.target, b.required_action))
    }));
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn sand_uses_one_roll_in_the_donor_order() {
        for roll in 1..=100 {
            let marked = dig_sand(roll, Some(MARKED_SAND_ACTION));
            let plain = dig_sand(roll, None);
            assert_eq!(marked == SandDig::Hole, roll <= 20);
            assert_ne!(marked, SandDig::Coin);
            assert_ne!(plain, SandDig::Hole);
            assert_eq!(plain == SandDig::Coin, roll == 1);
            assert_eq!(plain == SandDig::Scarab, roll > 95);
            assert_eq!(marked == SandDig::Scarab, roll > 95);
            assert_eq!(dig_sand(roll, Some(4668)), plain);
        }
        let catalogue = crystal_core_bindings();
        for tool in [3457, 5710, 9594, 9596, 9598] {
            let tool = format!("oteryn:item.tibia.i{tool}");
            assert!(is_shovel(&tool));
            let hole = dispatch(&catalogue, &tool, SAND, Some(MARKED_SAND_ACTION), 0)
                .expect("marked sand");
            assert_eq!(hole.binding.transformed, 615);
            assert_eq!(hole.first_deadline_unix_ms, Some(300_000));
            assert_eq!(hole.binding.decay[0].state, 606);
            assert!(dispatch(&catalogue, &tool, SAND, None, 0).is_none());
        }
        assert!(!is_shovel("oteryn:item.tibia.i3456"));
    }

    #[test]
    fn zirella_shovel_opens_the_tutorial_pile_for_thirty_seconds() -> Result<(), String> {
        let catalogue = crystal_core_bindings();
        let plan = dispatch(&catalogue, "oteryn:item.tibia.i3457", 7749, None, 1000)
            .ok_or("Zirella shovel binding")?;
        assert_eq!(plan.binding.transformed, 594);
        assert_eq!(plan.first_deadline_unix_ms, Some(31_000));
        assert_eq!(plan.binding.decay[0].state, 7749);
        assert!(plan.binding.yield_item.is_none());
        assert!(dispatch(&catalogue, "oteryn:item.tibia.i3456", 7749, None, 1000).is_none());
        Ok(())
    }

    #[test]
    fn source_decay_chains_follow_transformed_item_definitions() {
        let catalogue = crystal_core_bindings();
        for (target, seconds) in [
            (593, Some(60)),
            (606, Some(300)),
            (608, Some(300)),
            (21341, None),
        ] {
            let plan = dispatch(&catalogue, "oteryn:item.tibia.i3457", target, None, 1000)
                .expect("shovel");
            assert_eq!(
                plan.first_deadline_unix_ms,
                seconds.map(|s| 1000 + s * 1000)
            );
            assert_eq!(plan.binding.decay.len(), usize::from(seconds.is_some()));
        }
        let spice = dispatch(&catalogue, "oteryn:item.tibia.i3308", 17153, None, 0).expect("spice");
        assert_eq!(
            spice.binding.decay,
            vec![
                DecayStep {
                    state: 17152,
                    after: Duration::from_secs(21600)
                },
                DecayStep {
                    state: 17153,
                    after: Duration::from_secs(21600)
                }
            ]
        );
        let cane = dispatch(&catalogue, "oteryn:item.tibia.i3453", 5464, None, 0).expect("cane");
        assert!(cane.binding.decay.is_empty());
        assert_eq!(cane.first_deadline_unix_ms, None);
    }

    #[test]
    fn multitools_resolve_each_supported_target_family() {
        let catalogue = crystal_core_bindings();
        for tool in [
            "oteryn:item.tibia.i9594",
            "oteryn:item.tibia.i9596",
            "oteryn:item.tibia.i9598",
        ] {
            for (target, action, family) in [
                (593, None, TerrainTool::Shovel),
                (354, Some(101), TerrainTool::Pick),
                (3696, None, TerrainTool::Machete),
            ] {
                let plan =
                    dispatch(&catalogue, tool, target, action, 0).expect("multi-tool action");
                assert_eq!(plan.binding.tool, family);
            }
        }
        assert_eq!(
            dispatch(&catalogue, "oteryn:item.tibia.i9596", 5463, None, 0)
                .expect("multi-tool sickle")
                .binding
                .tool,
            TerrainTool::Sickle
        );
        for tool in ["oteryn:item.tibia.i9594", "oteryn:item.tibia.i9598"] {
            assert!(dispatch(&catalogue, tool, 5463, None, 0).is_none());
            assert!(dispatch(&catalogue, tool, 3653, None, 0).is_none());
        }
    }

    #[test]
    fn tool_dispatch_maps_qualified_pairs_and_refuses_wrong_targets() {
        let mut catalogue = crystal_core_bindings();
        catalogue.push(TerrainToolBinding {
            tool: TerrainTool::Machete,
            target: 9001,
            required_action: None,
            transformed: 9002,
            yield_item: None,
            decay: vec![DecayStep {
                state: 9001,
                after: Duration::from_secs(60),
            }],
        });
        catalogue.push(TerrainToolBinding {
            tool: TerrainTool::Crowbar,
            target: 9010,
            required_action: None,
            transformed: 9011,
            yield_item: None,
            decay: Vec::new(),
        });
        // Fixture-only sickle mapping keeps generic family coverage; no real sickle target
        // is admitted without source evidence.
        catalogue.push(TerrainToolBinding {
            tool: TerrainTool::Sickle,
            target: 9020,
            required_action: None,
            transformed: 9021,
            yield_item: None,
            decay: Vec::new(),
        });
        let cases = [
            ("oteryn:item.tibia.i3457", 593, 594),
            ("oteryn:item.tibia.i3457", 606, 607),
            ("oteryn:item.tibia.i5710", 608, 609),
            ("oteryn:item.tibia.i3457", 867, 868),
            ("oteryn:item.tibia.i5710", 867, 868),
            ("oteryn:item.tibia.i3456", 354, 394),
            ("oteryn:item.tibia.i3456", 867, 868),
            ("oteryn:item.tibia.i3308", 3696, 3695),
            ("oteryn:item.tibia.i3308", 3702, 3701),
            ("oteryn:item.tibia.i3308", 17153, 17151),
            ("oteryn:item.tibia.i3330", 17153, 17151),
            ("oteryn:item.tibia.i9594", 17153, 17151),
            ("oteryn:item.tibia.i3308", 9001, 9002),
            ("oteryn:item.tibia.i3453", 3653, 3651),
            ("oteryn:item.tibia.i9596", 3653, 3651),
            ("oteryn:item.tibia.i3453", 5464, 5463),
            ("oteryn:item.tibia.i9596", 5464, 5463),
            ("oteryn:item.tibia.i3293", 5463, 5462),
            ("oteryn:item.tibia.i3456", 593, 594),
            ("oteryn:item.tibia.i3456", 606, 615),
            ("oteryn:item.tibia.i3456", 608, 609),
            ("oteryn:item.tibia.i3293", 9020, 9021),
            ("oteryn:item.tibia.i3304", 9010, 9011),
            ("oteryn:item.tibia.i9598", 9010, 9011),
            ("oteryn:item.tibia.i3457", 21341, 21342),
        ];
        for (tool, target, transformed) in cases {
            assert_eq!(
                dispatch(
                    &catalogue,
                    tool,
                    target,
                    (target == 354).then_some(101),
                    1_000
                )
                .expect("admitted tool binding")
                .binding
                .transformed,
                transformed
            );
            assert!(dispatch(&catalogue, tool, target + 10_000, None, 1_000).is_none());
        }
        assert!(dispatch(&catalogue, "oteryn:item.tibia.i9999", 867, None, 1_000).is_none());
    }

    #[test]
    fn fragile_ground_requires_the_source_action_and_deadline_overflow_fails_closed() {
        let catalogue = crystal_core_bindings();
        for state in [354, 355] {
            assert!(dispatch(&catalogue, "oteryn:item.tibia.i3456", state, None, 0).is_none());
            assert!(dispatch(&catalogue, "oteryn:item.tibia.i3456", state, Some(100), 0).is_none());
            assert!(dispatch(&catalogue, "oteryn:item.tibia.i3456", state, Some(101), 0).is_some());
        }
        assert!(dispatch(&catalogue, "oteryn:item.tibia.i3457", 867, None, i64::MAX).is_none());
    }

    #[test]
    fn schedules_absolute_decay_and_preserves_harvest_yield() {
        let catalogue = crystal_core_bindings();
        let wheat = dispatch(&catalogue, "oteryn:item.tibia.i3453", 3653, None, 10_000)
            .expect("admitted tool binding");
        assert_eq!(wheat.binding.yield_item, Some(3605));
        assert_eq!(wheat.first_deadline_unix_ms, Some(250_000));
        assert_eq!(
            wheat
                .binding
                .decay
                .iter()
                .map(|step| step.state)
                .collect::<Vec<_>>(),
            [3652, 3653]
        );
    }

    #[test]
    fn m08_rows_preserve_harvest_yields_multitools_and_crowbar_cask_regrowth() {
        let catalogue = crystal_core_bindings();
        for (target, transformed, deadline) in
            [(593, 594, 70_000), (606, 615, 310_000), (608, 609, 310_000)]
        {
            let plan = dispatch(&catalogue, "oteryn:item.tibia.i3456", target, None, 10_000)
                .expect("terrain pick binding");
            assert_eq!(plan.binding.transformed, transformed);
            assert_eq!(plan.first_deadline_unix_ms, Some(deadline));
            assert_eq!(plan.binding.decay.len(), 1);
            assert_eq!(plan.binding.decay[0].state, target);
        }
        for (target, transformed) in [(7200, 7236), (21341, 21342)] {
            let plan = dispatch(&catalogue, "oteryn:item.tibia.i3456", target, None, 0)
                .expect("terrain pick binding");
            assert_eq!(plan.binding.transformed, transformed);
            assert!(plan.binding.decay.is_empty());
            assert_eq!(plan.first_deadline_unix_ms, None);
        }
        let sickle =
            dispatch(&catalogue, "oteryn:item.tibia.i3293", 5463, None, 0).expect("sickle binding");
        assert_eq!(sickle.binding.yield_item, Some(5466));
        for tool in ["oteryn:item.tibia.i3304", "oteryn:item.tibia.i9598"] {
            let cask = dispatch(&catalogue, tool, 4848, Some(40041), 10_000)
                .expect("crowbar quest cask binding");
            assert_eq!(cask.binding.transformed, 3134);
            assert_eq!(cask.first_deadline_unix_ms, Some(190_000));
        }
        for tool in ["oteryn:item.tibia.i3453", "oteryn:item.tibia.i9596"] {
            let cane = dispatch(&catalogue, tool, 5464, None, 10_000).expect("scythe cane binding");
            assert_eq!(cane.binding.yield_item, Some(5466));
        }
    }
    #[test]
    fn worldchg_voice_source_homes_choices_and_slot_identity() {
        for (draw, expected) in [
            (0, "oteryn:creature.diamond_servant"),
            (1_u64 << 62, "oteryn:creature.golden_servant"),
            (u64::MAX, "oteryn:creature.iron_servant"),
        ] {
            let sources = voice_servants(|_| draw);
            for (ordinal, (creature, home)) in sources.into_iter().enumerate() {
                assert_eq!(creature, expected);
                assert_eq!(voice_servant_ordinal(home), u8::try_from(ordinal).ok());
            }
        }
        assert_eq!(voice_servant_ordinal((33313, 31852, 8)), None);
        assert_eq!(
            voice_mage(0),
            ("oteryn:creature.mad_mage", VOICE_MAGE_HOMES[0])
        );
        assert_eq!(
            voice_mage(u64::MAX),
            ("oteryn:creature.mad_mage", VOICE_MAGE_HOMES[2])
        );
    }
}
