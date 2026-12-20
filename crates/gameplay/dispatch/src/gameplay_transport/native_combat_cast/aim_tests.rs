//! WU26-14 (Winter Update 2026 test server): the target options of the native wave and beam
//! spells take the ordinary path's rule and resolver, with the genuine sample spells.
#![allow(clippy::unwrap_used)]

use super::super::ordinary_combat::{Aim, aimed_origin};
use super::*;

fn source(key: &str) -> SpellDefinition {
    let catalog: Value = serde_json::from_slice(include_bytes!(
        "../../../../../../tools/content-schema/spell-authoring/samples/executable-spell-catalog.json"
    ))
    .unwrap();
    let row = catalog["bundles"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["bundle"]["spell"]["identity"]["key"] == key)
        .unwrap();
    oteryn_gameplay_content::content::spell_data::authoring::spell_from_bundle(
        &row["bundle"],
        &row["dependencies"],
    )
    .unwrap()
}

fn cast(target: SpellTarget, aim_at_target: bool) -> SpellCastIntent {
    SpellCastIntent {
        spell: std::num::NonZeroU32::MIN,
        target,
        aim_at_target,
    }
}

fn at(x: i32, y: i32) -> TilePosition {
    TilePosition { x, y, floor: 7 }
}

fn cursor(x: i32, y: i32) -> SpellTarget {
    SpellTarget::Position(oteryn_protocol_oteryn::actor_spell::SpellTargetPosition {
        x,
        y,
        floor: 7,
    })
}

#[test]
fn native_energy_beam_uses_only_its_stage_footprint() -> Result<(), &'static str> {
    let spell = source("candidate:spell/energy_beam");
    let Execution::NativeProfile(profile) = &spell.execution else {
        return Err("Energy Beam must use its native recipe");
    };
    let parameters = &profile.spell()["execution"]["native_behavior"]["parameters"];
    let caster = at(100, 100);
    let origin = at(101, 100);
    let footprint = |stage| {
        wheel_combat_footprint(&spell, parameters, stage, caster, origin, Direction::East)
            .map_err(|_| "valid Wheel footprint")?
            .ok_or("expected fixed Wheel footprint")
    };
    assert_eq!(footprint(0)?, (101..=105).map(|x| at(x, 100)).collect());
    let enhanced = footprint(1)?;
    assert_eq!(
        enhanced,
        (101..=107)
            .flat_map(|x| (99..=101).map(move |y| at(x, y)))
            .collect()
    );
    assert!(!enhanced.contains(&at(120, 112)));
    Ok(())
}

#[test]
fn native_waves_and_beams_accept_target_and_cursor_aim() {
    for (key, native) in [
        ("candidate:spell/energy_beam", "wheel_combat"),
        ("candidate:spell/energy_wave", "wheel_combat"),
        ("candidate:spell/front_sweep", "wheel_combat"),
        ("candidate:spell/great_energy_beam", "wheel_combat"),
        ("candidate:spell/strong_ice_wave", "wheel_combat"),
        ("candidate:spell/balanced_brawl", "monster_ai_override"),
    ] {
        let spell = source(key);
        assert_eq!(
            native_aim(native, &spell, &cast(SpellTarget::None, true)),
            Ok(Some(Aim::Target)),
            "{key}"
        );
        assert_eq!(
            native_aim(native, &spell, &cast(cursor(104, 101), true)),
            Ok(Some(Aim::Cursor(at(104, 101)))),
            "{key}"
        );
        // A facing cast and ATTACK_TARGET keep their native handling.
        assert_eq!(
            native_aim(native, &spell, &cast(SpellTarget::None, false)),
            Ok(None),
            "{key}"
        );
        assert_eq!(
            native_aim(native, &spell, &cast(SpellTarget::AttackTarget, true)),
            Ok(None),
            "{key}"
        );
    }
    // The resolver they share: a target east of a north-facing caster turns the wave east from
    // the caster-adjacent tile, and without a point the facing stays.
    assert_eq!(
        aimed_origin(at(100, 100), Some(Direction::North), Some(at(104, 101))),
        Ok((at(101, 100), Direction::East))
    );
    assert_eq!(
        aimed_origin(at(100, 100), Some(Direction::North), None),
        Ok((at(100, 99), Direction::North))
    );
}

#[test]
fn native_aim_keeps_delayed_strikes_and_refuses_non_directional_spells() {
    let strike = source("candidate:spell/death_echo");
    for target in [
        SpellTarget::None,
        cursor(101, 100),
        SpellTarget::AttackTarget,
    ] {
        assert_eq!(
            native_aim("delayed_strike", &strike, &cast(target, true)),
            Ok(None),
            "{target:?}"
        );
    }
    let mend = source("candidate:spell/mass_spirit_mend");
    for target in [SpellTarget::None, cursor(101, 100)] {
        assert_eq!(
            native_aim("mass_spirit_mend", &mend, &cast(target, true)),
            Err(SpellCastDisposition::Rejected),
            "{target:?}"
        );
    }
    assert_eq!(
        native_aim("mass_spirit_mend", &mend, &cast(SpellTarget::None, false)),
        Ok(None)
    );
}

#[test]
fn mana_spent_advances_magic_level_at_sourced_threshold() -> Result<(), &'static str> {
    use crate::content::training_formula::CompiledTrainingFormula;
    use crate::durability::character_build::DurableBuildState;
    use crate::spell::cast::CharacterCastFacts;
    use crate::spell::harmony::HarmonyMultiplier;
    use crate::spell::{CasterPremium, CasterState, ManaCost, Vocation};

    let spell = source("candidate:spell/energy_beam");
    let ManaCost::Fixed(cost) = spell.mana else {
        return Err("Energy Beam must have a fixed mana cost");
    };
    assert!(cost > 0);
    let formula = CompiledTrainingFormula::from_profile(
        include_bytes!(
            "../../../../../../tools/content-schema/native-gameplay/build-training.json"
        ),
        "content-1",
    )
    .unwrap();
    let position = at(100, 100);
    let now = SemanticTimeMicros::from_micros(1_000);
    let operational = OperationalCastFacts {
        caster_position: position,
        target_position: None,
        target: None,
        line_of_sight_clear: Some(true),
        direction_available: true,
        wheel_unlocked: None,
        in_protection_zone: false,
        target_tile_solid: None,
        target_tile_creature: None,
    };
    let caster = CasterState {
        vocation: Vocation::Sorcerer,
        level: 100,
        magic_level: 3,
        premium: CasterPremium::NotCurrent,
        mana: cost,
        max_mana: cost,
        soul: 0,
        learned: BTreeSet::new(),
        attack_skill: 0,
        attack_value: 0,
        attack_factor: 0.0,
        shielding_skill: 0,
        melee_weapon: false,
        shield_defense: None,
        harmony_multiplier: HarmonyMultiplier::ONE,
    };
    let facts = NativeCombatFacts {
        now_ms: now.get() / 1_000,
        stage: 0,
        inputs: FormulaInputs {
            level: caster.level,
            magic_level: caster.magic_level,
            base_power: spell.base_power,
            attack_skill: caster.attack_skill,
            attack_value: caster.attack_value,
            attack_factor: caster.attack_factor,
            shielding_skill: caster.shielding_skill,
            shield_defense: caster.shield_defense,
        },
        maximum_mana: caster.max_mana,
        caster: 1,
        caster_position: position,
        area_origin: at(100, 99),
        area_sight_origin: position,
        direction: Direction::North,
        explicit_target: None,
        attacked_target: None,
        targets: Vec::new(),
        clear_sight: Default::default(),
        floor_change_tiles: Default::default(),
        elemental_stance: ElementalStance::None,
        incoming_hit: None,
    };
    let occurrence =
        BuildOccurrence::from_bytes([0, 0, 0, 0, 0, 0, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, 1])
            .unwrap();

    // Tier 2, TibiaWiki BR Magic Level Table r209576: Mage level 4 requires 2,130 mana.
    for (total, expected) in [(2_129, None), (2_130, Some((4, 0)))] {
        let mut state = PlayerSpellState::new(
            CharacterCastFacts {
                vocation: caster.vocation,
                level: caster.level,
                magic_level: caster.magic_level,
                max_health: 100,
                max_mana: caster.max_mana,
                max_soul: caster.soul,
            },
            0,
            0,
        )
        .unwrap();
        let build =
            DurableBuildState::new("sorcerer", (3, total - u64::from(cost)), [(10, 0); 7]).unwrap();
        state.enable_owned_training(&build, &formula).unwrap();
        let (paid, _) = paid_combat(
            &state,
            &spell,
            &operational,
            &facts,
            None,
            None,
            None,
            now,
            &mut |low, _| low,
            &caster,
        )
        .unwrap();
        assert_eq!(paid.anchor.paid_mana, cost);
        assert_eq!(paid.next.vitals().mana, 0);
        let training = state
            .prepare_paid_training(&paid.next, &paid.anchor, &formula, occurrence, now.get())
            .unwrap();
        assert_eq!(
            training.request().map(|request| request.after.magic()),
            expected,
            "total mana spent: {total}",
        );
        let preview = training.qualified_preview(&paid.next).unwrap();
        assert_eq!(
            preview.character_facts().magic_level,
            expected.map_or(caster.magic_level, |(level, _)| u32::from(level)),
        );
    }
    Ok(())
}
