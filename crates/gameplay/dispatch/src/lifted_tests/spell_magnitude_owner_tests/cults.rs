use super::*;

#[test]
fn cults_zarcorix_reflects_spell_damage_and_preserves_the_original_hit() {
    use crate::foundation::{CommandId, CommandRef};
    use crate::gameplay_transport::actor_spell::{
        ChannelSpellStates, commit_owner_batch, stage_player_batch_with_magnitude,
    };
    use crate::spell::cast::{WheelEquipment, WheelHand};
    use crate::spell::combat_batch::{OwnerCombatBatch, SpellOccurrenceBinding};
    use oteryn_gameplay_progression::wheel_effects::WheelRuntimeEffects;

    let mut f =
        fixture_with_source_kind(0, true, true, Some("oteryn:creature.zarcorix_of_yalahar"));
    f.attributes.policy = MagnitudePolicy::BaselineTest;
    f.attributes.owner_revisions = Some((1, 1, Some(1)));
    f.attributes.base_critical_chance_permyriad = Some(0);
    f.attributes.equipment_critical_chance_permyriad = Some(0);
    f.attributes.fatal_chance_permyriad = Some(ExactRatio {
        numerator: 0,
        denominator: 1,
    });
    f.attributes.wheel_flat_damage = Some(0);
    // Ballistic Mastery lowers Zarcorix's authored 100% physical resistance
    // by two points. Exercise a real hit without replacing the source profile.
    f.attributes.wheel_effects = Some(WheelRuntimeEffects {
        active_unique_perks: ["ballistic_mastery".into()].into(),
        ..WheelRuntimeEffects::default()
    });
    f.state.install_wheel_equipment(Some(WheelEquipment {
        weapon_hand: Some(WheelHand {
            ammunition: Some(crate::content::ReferenceAmmoType::Arrow),
            ..WheelHand::default()
        }),
        ..WheelEquipment::default()
    }));
    let target = f.bindings[1].actor;
    let target_before = f
        .runtime
        .companion_snapshot(target)
        .expect("actual Zarcorix")
        .health;
    let mut plan = plan();
    let NativeCombatPlan::Combat(combat) = &mut plan else {
        panic!("Combat plan")
    };
    combat.element = Element::Physical;
    combat.hits.truncate(1);
    combat.hits[0].magnitude = 400;
    combat.hits[0].bonus_percent = 0;
    combat.hits[0].side_percent = None;
    combat.block_armor = true;
    let mut magnitude = qualify(&f, &plan).expect("real source magnitude owner");
    magnitude.bind_intrinsic_weapon_damage(IntrinsicWeaponDamage {
        physical_attack: 25,
        elemental_attack: 25,
        element: crate::content::ProjectV2RangedElement::Fire,
    });
    let batch = OwnerCombatBatch {
        caster: f.caster,
        attacker: f.attributes.binding.character,
        current_lease_generation: 1,
        command: CommandRef::new(f.session, CommandId::new(80).expect("command")),
        occurrence: SpellOccurrenceBinding {
            id: "cults:zarcorix:reflection".into(),
            revisions: ["rules:1", "content:1", "world:1", "formula:1", "sim:1"].map(str::to_owned),
        },
        binding: b"cults:zarcorix:actual-magnitude".to_vec(),
        anchor: None,
        now_us: Some(oteryn_simulation_determinism::SemanticTimeMicros::from_micros(100_123)),
        now_ms: 100,
        effects: Vec::new(),
        deferred: None,
    };
    let lowered = crate::spell::combat_batch::lower_native(
        &f.runtime,
        batch,
        1,
        &plan,
        &f.bindings,
        0,
        &mut |plan, hit, base| {
            magnitude.finish_with_damage_healing(plan, hit, base, &mut |low, _| low)
        },
    )
    .expect("final post-block and resistance source damage");
    let [primary, secondary] = magnitude
        .damage_components()
        .next()
        .expect("split hit")
        .post_block();
    assert!(primary > 0);
    assert_eq!(secondary, 0, "Zarcorix absorbs the fire component");
    let mut states = ChannelSpellStates::default();
    states
        .initialize(
            &f.runtime,
            f.caster,
            f.session,
            FACTS,
            (0, 0),
            oteryn_simulation_determinism::SemanticTimeMicros::from_micros(0),
        )
        .expect("caster owner");
    assert!(states.replace_owned_player_state_test_fixture(
        &f.runtime,
        f.caster,
        f.session,
        f.state.clone()
    ));
    let before = f.state.vitals();
    let preflight = stage_player_batch_with_magnitude(
        &f.runtime,
        &states,
        &lowered.batch,
        None,
        Some(&magnitude),
    )
    .expect("reflection joins sealed source successor");
    let staged = f
        .runtime
        .stage_spell_batch(&lowered.batch)
        .expect("actual creature damage staging");
    let receipt = commit_owner_batch(&mut f.runtime, &mut states, staged, Some(preflight))
        .expect("one physical and caster commit");
    assert!(receipt.applied);
    let target_after = f
        .runtime
        .companion_snapshot(target)
        .expect("live Zarcorix")
        .health;
    let after = states
        .read_owned_player_state_test_snapshot(&f.runtime, f.caster, f.session)
        .expect("current attacker")
        .vitals();
    let received = target_before - target_after;
    assert_eq!(received, primary + secondary);
    // combatBlockHit's native 300% species reflection, capped at 1% of the
    // caster's maximum HP, precedes the Lua callback that returns the full hit.
    // The fixture's active 15% Avatar reduction (wheel.rs, rounded up) then
    // lowers the returned hit: 185 max HP caps it at 2 and the caster loses 1.
    let native = (primary * 3).min(i64::from(before.max_health.div_ceil(100)));
    let returned = native - (native * 15 + 99) / 100;
    assert_eq!(returned, 1);
    assert_eq!(i64::from(before.health - after.health), received + returned);
    let replay = f
        .runtime
        .stage_spell_batch(&lowered.batch)
        .expect("physical receipt replay");
    let receipt = commit_owner_batch(&mut f.runtime, &mut states, replay, None)
        .expect("replay joins no new caster successor");
    assert!(!receipt.applied);
    assert_eq!(
        states
            .read_owned_player_state_test_snapshot(&f.runtime, f.caster, f.session)
            .expect("retained caster")
            .vitals(),
        after
    );
}
