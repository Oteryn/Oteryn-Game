#![allow(clippy::expect_used)]

use super::*;
use crate::ability::{AbilityOccurrence, RevisionSet};
use crate::foundation::{CharacterId, CommandId, CommandRef, MovementLocalPosition};
use crate::gameplay_transport::actor_spell::tests::{FACTS, wound};
use crate::spell::cast::{CastContext, cast, v1_spell_book};
use crate::spell::combat_batch::{OwnerCombatEffect, SpellOccurrenceBinding};
use oteryn_protocol_oteryn::actor_spell::{SpellCastIntent, SpellTarget};
use oteryn_simulation_determinism::SemanticTimeMicros;
use std::num::NonZeroU32;

struct Fixture {
    runtime: ChannelRuntimeV1,
    states: ChannelSpellStates,
    caster: ExactActorRef,
    target: ExactActorRef,
    session: GameSessionId,
    next: PlayerSpellState,
    batch: OwnerCombatBatch,
}
fn fixture() -> Fixture {
    fixture_with_capacity(2)
}

fn fixture_with_capacity(capacity: usize) -> Fixture {
    fixture_with_position_context(capacity, false)
}

fn fixture_with_position_context(capacity: usize, pinned: bool) -> Fixture {
    let (mut runtime, caster, session) = super::super::tests::runtime_with_capacity(31, capacity);
    let position = MovementLocalPosition {
        x: 10,
        y: 10,
        floor: 7,
    };
    if pinned {
        runtime.initialize_pinned_test_position(caster, position)
    } else {
        runtime.initialize_movement_test_position(caster, position)
    }
    .expect("position");
    let position = MovementLocalPosition {
        x: 11,
        y: 10,
        floor: 7,
    };
    let target = if pinned {
        runtime.admit_pinned_test_creature(position)
    } else {
        runtime.admit_test_creature(position)
    }
    .expect("physical target");
    let mut states = ChannelSpellStates::default();
    let now = SemanticTimeMicros::from_micros(100_000);
    states
        .initialize(
            &runtime,
            caster,
            session,
            crate::spell::cast::CharacterCastFacts { level: 20, ..FACTS },
            (0, 0),
            now,
        )
        .expect("Character-owned actor state");
    wound(&mut states, caster, session, 20);
    let before = states
        .get(&runtime, caster, session)
        .expect("current state");
    let occurrence = AbilityOccurrence::new(
        "spell-cast:atomic",
        RevisionSet::new("rules:1", "content:1", "world:1", "formula:1", "sim:1")
            .expect("revisions"),
    )
    .expect("occurrence");
    let atom = crate::spell::combat_execution::actor_atom(caster);
    let next = cast(
        &v1_spell_book().expect("real V1 book"),
        before,
        &SpellCastIntent {
            spell: NonZeroU32::new(1).expect("cure poison"),
            target: SpellTarget::None,
            aim_at_target: false,
        },
        CastContext {
            caster: &atom,
            owner_scope: "channel-owner",
            occurrence: occurrence.clone(),
            now,
            draw: &mut |_, maximum| maximum,
        },
    )
    .expect("actual common payment");
    let batch = OwnerCombatBatch {
        caster,
        attacker: CharacterId::decode(&[1, 0x90, 0, 0, 0, 40, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, 40])
            .expect("character"),
        current_lease_generation: 1,
        command: CommandRef::new(session, CommandId::new(1).expect("command")),
        occurrence: SpellOccurrenceBinding::from(occurrence),
        binding: b"qualified:atomic-owner-integration".to_vec(),
        anchor: Some(
            next.payment_anchor_from(before)
                .expect("actual cost and cooldowns"),
        ),
        now_us: None,
        now_ms: 100,
        effects: vec![
            OwnerCombatEffect {
                target,
                sub_ordinal: 0,
                change: OwnerCombatChange::Damage {
                    target_atom: "test:creature".into(),
                    magnitude: 3,
                },
            },
            OwnerCombatEffect {
                target: caster,
                sub_ordinal: 1,
                change: OwnerCombatChange::Heal {
                    target_atom: atom,
                    magnitude: 9,
                },
            },
        ],
        deferred: None,
    };
    Fixture {
        runtime,
        states,
        caster,
        target,
        session,
        next,
        batch,
    }
}
fn target_health(f: &Fixture) -> i64 {
    f.runtime
        .creature_combat_facts(f.target, 100)
        .expect("real creature HP")
        .health
}

fn due_focus_fixture() -> (
    Fixture,
    crate::spell::magnitude_owner::PreparedMagnitudeOwner,
) {
    use crate::spell::combat_batch::{DeferredCommitAuthority, LiveActorBinding};
    use crate::spell::magnitude_owner::{
        MagnitudeOwnedAttributes, MagnitudeOwnerBinding, MagnitudePolicy, PreparedMagnitudeOwner,
    };
    use crate::spell::native_combat::{CombatPlan, Element, NativeCombatPlan};
    let mut f = fixture();
    let staged = f
        .runtime
        .stage_spell_batch(&f.batch)
        .expect("committed parent source");
    let proof = stage_player_batch(&f.runtime, &f.states, &f.batch, Some(f.next.clone()))
        .expect("parent player owner");
    commit_owner_batch(&mut f.runtime, &mut f.states, staged, Some(proof)).expect("parent receipt");
    let parent_binding = f.batch.binding.clone();
    let mut caster = PlayerSpellState::new(
        crate::spell::cast::CharacterCastFacts {
            vocation: crate::spell::Vocation::Sorcerer,
            level: 500,
            magic_level: 20,
            max_health: 1_000,
            max_mana: 500,
            max_soul: 100,
        },
        0,
        0,
    )
    .expect("current Character state");
    caster
        .apply_owner_promotion_transition(true, true, Some(20_000_000))
        .expect("current Premium");
    let mut effects = oteryn_gameplay_progression::wheel_effects::WheelRuntimeEffects::default();
    effects.active_unique_perks.insert("focus_mastery".into());
    caster.install_wheel_effects(effects.clone());
    caster
        .complete_wheel_focus_cast(true, 0)
        .expect("previous Focus Combat");
    *f.states
        .get_mut(&f.runtime, f.caster, f.session)
        .expect("actual caster owner") = caster;
    f.batch.anchor = None;
    f.batch.effects.clear();
    f.batch.binding = b"qualified:atomic-owner-integration:due-empty".to_vec();
    f.batch.now_us = Some(SemanticTimeMicros::from_micros(1_100_000));
    f.batch.now_ms = 1_100;
    let stamp = f.runtime.issue_owner_work().expect("current owner turn");
    let binding = f.runtime.binding();
    f.batch.deferred = Some(
        DeferredCommitAuthority::from_due(
            f.runtime.owner_fence().expect("current scope fence"),
            binding.runtime_scope(),
            binding.scope_generation(),
            stamp,
            1,
            1,
            parent_binding,
            &f.batch,
        )
        .expect("genuine current deferred authority"),
    );
    let state = f
        .states
        .get(&f.runtime, f.caster, f.session)
        .expect("caster");
    let attributes = MagnitudeOwnedAttributes {
        policy: MagnitudePolicy::BaselineTest,
        item_augments: vec![],
        owner_revisions: Some((1, 1, Some(1))),
        binding: MagnitudeOwnerBinding {
            actor: f.caster,
            session: f.session,
            character: f.batch.attacker,
            lease_generation: f.batch.current_lease_generation,
            player_revision: state.revision(),
            content_digest: f.runtime.content_pin().server_artifact_digest(),
        },
        base_critical_chance_permyriad: None,
        base_critical_extra_permyriad: None,
        equipment_critical_chance_permyriad: None,
        equipment_critical_extra_permyriad: None,
        fatal_chance_permyriad: None,
        armor_penetration_permyriad: None,
        elemental_pierce_permyriad: None,
        wheel_effects: Some(effects),
        wheel_flat_damage: None,
        wheel_flat_healing: None,
        source_damage_multiplier_percent: None,
        source_healing_multiplier_percent: None,
        healing_dealt_percent: None,
        monster_armor_disabled: None,
        inactive_extra_stages: None,
    };
    let plan = NativeCombatPlan::Combat(CombatPlan {
        element: Element::Death,
        area: None,
        hits: vec![],
        cooldown_ms: None,
        shared_cooldown: None,
        reduce_all_spell_cooldowns_ms: 0,
        block_armor: false,
        use_weapon_charges: false,
        weapon_missile: false,
        dispel_paralysis_targets: vec![],
        resolve_critical_and_fatal_once: true,
    });
    let mut magnitude = PreparedMagnitudeOwner::qualify(
        &f.runtime,
        state,
        f.caster,
        f.session,
        Some(&attributes),
        &plan,
        &[LiveActorBinding {
            source_id: 1,
            actor: f.caster,
            target_atom: crate::spell::combat_execution::actor_atom(f.caster),
        }],
        &[],
        f.batch.now_ms,
    )
    .expect("qualified empty area with actual caster predecessor");
    let catalog: serde_json::Value = serde_json::from_slice(include_bytes!(
        "../../../../../tools/content-schema/spell-authoring/samples/executable-spell-catalog.json"
    ))
    .expect("source spell catalogue");
    let row = catalog["bundles"]
        .as_array()
        .expect("bundles")
        .iter()
        .find(|row| row["bundle"]["spell"]["identity"]["key"] == "candidate:spell/death_echo")
        .expect("actual Death Echo source");
    let spell = oteryn_gameplay_content::content::spell_data::authoring::spell_from_bundle(
        &row["bundle"],
        &row["dependencies"],
    )
    .expect("qualified Death Echo");
    magnitude
        .select_item_spell(&spell)
        .expect("due Combat source");
    (f, magnitude)
}

#[test]
fn empty_due_combat_consumes_focus_with_the_player_owner_and_exact_replay_preserves_rearmed_focus()
{
    let (mut f, magnitude) = due_focus_fixture();
    let before = f
        .states
        .get(&f.runtime, f.caster, f.session)
        .expect("before")
        .clone();
    assert_eq!(before.wheel_focus_damage_percent(1_100_000), 35);
    let mut unqualified = f.batch.clone();
    unqualified.deferred = None;
    assert!(
        f.runtime.stage_spell_batch(&unqualified).is_err(),
        "empty batches require the actual scheduler token"
    );
    let mut substituted = f.batch.clone();
    substituted.binding.push(1);
    assert!(
        f.runtime.stage_spell_batch(&substituted).is_err(),
        "the token binds the exact due batch"
    );
    assert!(
        stage_due_player_batch(&f.runtime, &f.states, &substituted, &magnitude).is_err(),
        "the player preflight independently requires the same exact deferred proof"
    );
    let mut phase_zero = f.batch.clone();
    phase_zero.command = CommandRef::new(f.session, CommandId::new(2).expect("fresh command"));
    phase_zero.deferred = None;
    let stamp = f.runtime.issue_owner_work().expect("owner stamp");
    let binding = f.runtime.binding();
    phase_zero.deferred = Some(
        crate::spell::combat_batch::DeferredCommitAuthority::from_due(
            f.runtime.owner_fence().expect("actual fence"),
            binding.runtime_scope(),
            binding.scope_generation(),
            stamp,
            0,
            2,
            f.batch
                .deferred
                .as_ref()
                .expect("source token")
                .canonical_binding()
                .to_vec(),
            &phase_zero,
        )
        .expect("data factory does not itself authorize a due phase"),
    );
    assert!(
        f.runtime.stage_spell_batch(&phase_zero).is_err(),
        "phase zero cannot authorize an empty deferred Combat even for a healthy caster"
    );
    assert!(
        stage_due_player_batch(&f.runtime, &f.states, &phase_zero, &magnitude).is_err(),
        "phase zero cannot prepare a Focus successor either"
    );
    let staged = f
        .runtime
        .stage_spell_batch(&f.batch)
        .expect("genuine empty due Combat");
    assert!(
        f.runtime.commit_spell_batch(staged).is_err(),
        "physical owner alone cannot consume a player Focus window"
    );
    assert_eq!(f.states.get(&f.runtime, f.caster, f.session), Some(&before));

    let staged = f
        .runtime
        .stage_spell_batch(&f.batch)
        .expect("same still-uncommitted phase");
    let proof = stage_due_player_batch(&f.runtime, &f.states, &f.batch, &magnitude)
        .expect("exact current player and numeric owners");
    let receipt = commit_owner_batch(&mut f.runtime, &mut f.states, staged, Some(proof))
        .expect("joined due commit");
    assert!(receipt.applied);
    assert!(receipt.effects.is_empty());
    let after = f
        .states
        .get(&f.runtime, f.caster, f.session)
        .expect("after");
    assert_eq!(after.wheel_focus_damage_percent(1_100_000), 0);
    assert_eq!(after.revision(), before.revision() + 1);
    assert_eq!(
        after.vitals(),
        before.vitals(),
        "empty area consumes no additional resource payment"
    );
    f.states
        .get_mut(&f.runtime, f.caster, f.session)
        .expect("current caster")
        .complete_wheel_focus_cast(true, 1_100_000)
        .expect("later Focus Combat");
    let rearmed = f
        .states
        .get(&f.runtime, f.caster, f.session)
        .expect("rearmed")
        .clone();
    let replay = f
        .runtime
        .stage_spell_batch(&f.batch)
        .expect("retained exact due receipt");
    assert!(!replay.will_apply());
    assert!(
        !commit_owner_batch(&mut f.runtime, &mut f.states, replay, None)
            .expect("receipt replay without old numerical proof")
            .applied
    );
    assert_eq!(
        f.states.get(&f.runtime, f.caster, f.session),
        Some(&rearmed)
    );
    assert_eq!(rearmed.wheel_focus_damage_percent(1_100_000), 35);
    assert_eq!(
        target_health(&f),
        17,
        "only the original source hit happened"
    );
}

#[test]
fn stale_or_missing_due_caster_refuses_focus_and_the_entire_prepared_commit() {
    let (mut f, magnitude) = due_focus_fixture();
    let staged = f
        .runtime
        .stage_spell_batch(&f.batch)
        .expect("physical preparation");
    let proof = stage_due_player_batch(&f.runtime, &f.states, &f.batch, &magnitude)
        .expect("player preparation");
    f.states
        .get_mut(&f.runtime, f.caster, f.session)
        .expect("actual current caster")
        .advance_batch_revision()
        .expect("independent owner change");
    let current = f
        .states
        .get(&f.runtime, f.caster, f.session)
        .expect("new predecessor")
        .clone();
    assert!(matches!(
        commit_owner_batch(&mut f.runtime, &mut f.states, staged, Some(proof)),
        Err(Error::SnapshotChanged)
    ));
    assert_eq!(
        f.states.get(&f.runtime, f.caster, f.session),
        Some(&current)
    );
    assert_eq!(current.wheel_focus_damage_percent(1_100_000), 35);
    assert!(stage_due_player_batch(&f.runtime, &f.states, &f.batch, &magnitude).is_err());
    assert!(
        f.runtime
            .stage_spell_batch(&f.batch)
            .expect("no physical phase receipt was installed")
            .will_apply()
    );
    f.states.actors.clear();
    assert!(stage_due_player_batch(&f.runtime, &f.states, &f.batch, &magnitude).is_err());
    assert_eq!(target_health(&f), 17);
}

#[test]
fn empty_due_focus_keeps_existing_deferred_authority_after_control_loss() {
    let (mut f, magnitude) = due_focus_fixture();
    f.runtime
        .record_control_loss(
            f.caster,
            f.session,
            crate::foundation::ControlLossMark {
                epoch: 1,
                grace_deadline: 500,
            },
        )
        .expect("actual same-actor loss");
    let mut unsealed = f.batch.clone();
    unsealed.deferred = None;
    assert!(f.runtime.stage_spell_batch(&unsealed).is_err());
    let staged = f
        .runtime
        .stage_spell_batch(&f.batch)
        .expect("already admitted due Combat");
    let proof = stage_due_player_batch(&f.runtime, &f.states, &f.batch, &magnitude)
        .expect("joined player owner recognizes the same exact scheduler token");
    assert!(
        commit_owner_batch(&mut f.runtime, &mut f.states, staged, Some(proof))
            .expect("joined deferred commit")
            .applied
    );
    assert_eq!(
        f.states
            .get(&f.runtime, f.caster, f.session)
            .expect("same physical caster")
            .wheel_focus_damage_percent(1_100_000),
        0
    );
    assert!(
        f.runtime
            .player_control_facts(f.caster, f.session)
            .expect("physical actor")
            .control_loss
            .is_some()
    );
}

#[test]
fn actual_creature_and_player_owners_commit_cost_heal_and_damage_once() {
    let mut f = fixture();
    let paid_mana = f.batch.anchor.as_ref().expect("anchor").paid_mana;
    let staged = f
        .runtime
        .stage_spell_batch(&f.batch)
        .expect("physical stage");
    let proof = stage_player_batch(&f.runtime, &f.states, &f.batch, Some(f.next.clone()))
        .expect("real player stage");
    let receipt = commit_owner_batch(&mut f.runtime, &mut f.states, staged, Some(proof))
        .expect("one owner turn");
    assert!(receipt.applied);
    let heal = receipt
        .effects
        .iter()
        .find(|effect| effect.sub_ordinal == 1)
        .expect("actual heal receipt")
        .health
        .expect("player HP transition");
    assert_eq!((heal.health_before, heal.health_after), (20, 29));
    let state = f
        .states
        .get(&f.runtime, f.caster, f.session)
        .expect("actual state");
    assert_eq!(
        (state.revision(), state.vitals().health, state.vitals().mana),
        (2, 29, 90 - paid_mana)
    );
    assert_eq!(target_health(&f), 17);
    let before = state.clone();
    let replay = f
        .runtime
        .stage_spell_batch(&f.batch)
        .expect("retained original batch");
    let replay_receipt =
        commit_owner_batch(&mut f.runtime, &mut f.states, replay, None).expect("receipt replay");
    assert!(!replay_receipt.applied);
    assert_eq!(replay_receipt.effects, receipt.effects);
    assert_eq!(f.states.get(&f.runtime, f.caster, f.session), Some(&before));
    assert_eq!(target_health(&f), 17);
}

#[test]
fn refused_player_atom_never_commits_an_earlier_creature_effect_or_cost() {
    let mut f = fixture();
    if let OwnerCombatChange::Heal { target_atom, .. } = &mut f.batch.effects[1].change {
        *target_atom = "actor:substituted".into();
    }
    let before = f
        .states
        .get(&f.runtime, f.caster, f.session)
        .expect("before")
        .clone();
    let _staged = f
        .runtime
        .stage_spell_batch(&f.batch)
        .expect("physical preparation is read-only");
    assert!(stage_player_batch(&f.runtime, &f.states, &f.batch, Some(f.next.clone())).is_err());
    assert_eq!(f.states.get(&f.runtime, f.caster, f.session), Some(&before));
    assert_eq!(target_health(&f), 20);
}

#[test]
fn changed_actual_player_predecessor_refuses_the_entire_prepared_transaction() {
    let mut f = fixture();
    let staged = f
        .runtime
        .stage_spell_batch(&f.batch)
        .expect("physical stage");
    let proof = stage_player_batch(&f.runtime, &f.states, &f.batch, Some(f.next.clone()))
        .expect("player stage");
    f.states
        .get_mut(&f.runtime, f.caster, f.session)
        .expect("actual actor")
        .advance_batch_revision()
        .expect("independent owner mutation");
    let current = f
        .states
        .get(&f.runtime, f.caster, f.session)
        .expect("current")
        .clone();
    assert!(matches!(
        commit_owner_batch(&mut f.runtime, &mut f.states, staged, Some(proof)),
        Err(Error::SnapshotChanged)
    ));
    assert_eq!(
        f.states.get(&f.runtime, f.caster, f.session),
        Some(&current)
    );
    assert_eq!(target_health(&f), 20);
}

fn source_light_successor(
    f: &Fixture,
) -> (
    oteryn_gameplay_foundation::foundation::condition::ConditionStore<String>,
    oteryn_gameplay_foundation::foundation::condition::ConditionStore<String>,
) {
    use oteryn_gameplay_domain::domain::condition::ConditionValues;
    use oteryn_gameplay_foundation::foundation::condition::ApplicationFacts;
    use oteryn_gameplay_foundation::foundation::condition::ConditionDefinition;
    use oteryn_gameplay_foundation::foundation::condition::ConditionSourceKind;
    let source: serde_json::Value = serde_json::from_slice(include_bytes!(
        "../../../../../tools/content-schema/spell-authoring/samples/executable-spell-catalog.json"
    ))
    .expect("source catalogue");
    let entry = source["bundles"]
        .as_array()
        .expect("bundles")
        .iter()
        .find(|row| row["bundle"]["spell"]["identity"]["key"] == "candidate:spell/light")
        .expect("real Light source");
    let effect: crate::spell::executable_catalog::EffectProfile =
        serde_json::from_value(entry["dependencies"]["effects"][0].clone()).expect("typed effect");
    let light = effect
        .condition
        .as_ref()
        .expect("light condition")
        .light
        .as_ref()
        .expect("source levels");
    let definition = ConditionDefinition::new(
        &effect.identity.key,
        1,
        ConditionValues::SpellLight {
            duration_ms: effect.duration_ms.expect("source lifetime"),
            level: light.level.try_into().expect("level"),
            color: light.color.try_into().expect("color"),
        },
    )
    .expect("actual condition definition");
    let expected = f
        .states
        .get(&f.runtime, f.caster, f.session)
        .expect("actual predecessor")
        .owned_conditions()
        .clone();
    let mut next = expected.clone();
    let root = oteryn_simulation_determinism::GameplayDecisionRoot::from_bytes([3; 32]);
    let facts = ApplicationFacts {
        now: 100_000,
        base_speed: 220,
        mana_shield_capacity: 0,
        target_reentry_protected: false,
        source_reentry_protected: false,
        target_is_player: true,
        decision_root: &root,
        occurrence: oteryn_simulation_determinism::DecisionOccurrenceId::from_bytes([4; 16]),
    };
    next.apply(
        &definition,
        Some("actor:source-light".into()),
        ConditionSourceKind::SelfUse,
        &[],
        &facts,
    )
    .expect("real store application");
    (expected, next)
}
#[test]
fn source_conditions_join_real_hp_payment_and_replay_without_second_installation() {
    let mut f = fixture();
    let (expected, next) = source_light_successor(&f);
    f.batch.effects.push(OwnerCombatEffect {
        target: f.caster,
        sub_ordinal: 2,
        change: OwnerCombatChange::PlayerConditions {
            expected: Box::new(expected),
            next: Box::new(next.clone()),
        },
    });
    let staged = f
        .runtime
        .stage_spell_batch(&f.batch)
        .expect("physical batch");
    // The physical owner cannot commit a player condition without the actual
    // player predecessor proof, even with a correctly encoded condition body.
    assert!(commit_owner_batch(&mut f.runtime, &mut f.states, staged, None).is_err());
    assert_eq!(target_health(&f), 20);
    let staged = f
        .runtime
        .stage_spell_batch(&f.batch)
        .expect("unmutated owner");
    let proof = stage_player_batch(&f.runtime, &f.states, &f.batch, Some(f.next.clone()))
        .expect("actual condition predecessor proof");
    assert!(
        commit_owner_batch(&mut f.runtime, &mut f.states, staged, Some(proof))
            .expect("joined commit")
            .applied
    );
    let before = f
        .states
        .get(&f.runtime, f.caster, f.session)
        .expect("committed player")
        .clone();
    assert_eq!(before.owned_conditions(), &next);
    assert_eq!(target_health(&f), 17);
    let replay = f
        .runtime
        .stage_spell_batch(&f.batch)
        .expect("retained exact original");
    assert!(
        !commit_owner_batch(&mut f.runtime, &mut f.states, replay, None)
            .expect("physical receipt")
            .applied
    );
    assert_eq!(f.states.get(&f.runtime, f.caster, f.session), Some(&before));
    assert_eq!(target_health(&f), 17);
}
#[test]
fn source_condition_predecessor_substitution_refuses_entire_hp_and_cost_batch() {
    let mut f = fixture();
    let (_, next) = source_light_successor(&f);
    f.batch.effects.push(OwnerCombatEffect {
        target: f.caster,
        sub_ordinal: 2,
        change: OwnerCombatChange::PlayerConditions {
            expected: Box::new(next.clone()),
            next: Box::new(next),
        },
    });
    let before = f
        .states
        .get(&f.runtime, f.caster, f.session)
        .expect("actual predecessor")
        .clone();
    assert!(stage_player_batch(&f.runtime, &f.states, &f.batch, Some(f.next.clone())).is_err());
    assert_eq!(f.states.get(&f.runtime, f.caster, f.session), Some(&before));
    assert_eq!(target_health(&f), 20);
}

// Canary/Crystal healing removes paralysis in the same owner transaction as HP.
// This verifies the real condition owner, rather than a planner-only effect list.
fn fixture_with_paralysis() -> Result<Fixture, String> {
    use oteryn_gameplay_domain::domain::condition::ConditionValues;
    use oteryn_gameplay_domain::domain::condition::SpeedRange;
    use oteryn_gameplay_foundation::foundation::condition::ApplicationFacts;
    use oteryn_gameplay_foundation::foundation::condition::ConditionDefinition;
    use oteryn_gameplay_foundation::foundation::condition::ConditionSourceKind;
    let mut f = fixture();
    let before = f
        .states
        .get(&f.runtime, f.caster, f.session)
        .ok_or("live predecessor")?
        .owned_conditions()
        .clone();
    let mut paralysed = before.clone();
    let root = oteryn_simulation_determinism::GameplayDecisionRoot::from_bytes([5; 32]);
    let definition = ConditionDefinition::new(
        "source.paralysis",
        1,
        ConditionValues::Speed {
            paralysis: true,
            range: SpeedRange {
                a_min: 0,
                a_max: 0,
                b_min: 40,
                b_max: 40,
            },
            duration_ms: 10000,
        },
    )
    .ok_or("source paralysis")?;
    paralysed
        .apply(
            &definition,
            Some("actor:monster".into()),
            ConditionSourceKind::Creature,
            &[],
            &ApplicationFacts {
                now: 100_000,
                base_speed: 220,
                mana_shield_capacity: 0,
                target_reentry_protected: false,
                source_reentry_protected: false,
                target_is_player: true,
                decision_root: &root,
                occurrence: oteryn_simulation_determinism::DecisionOccurrenceId::from_bytes(
                    [6; 16],
                ),
            },
        )
        .map_err(|error| format!("actual condition installation: {error:?}"))?;
    f.states
        .get_mut(&f.runtime, f.caster, f.session)
        .ok_or("condition owner")?
        .apply_batch_conditions(&before, &paralysed)
        .map_err(|error| format!("live condition: {error:?}"))?;
    f.next
        .apply_batch_conditions(&before, &paralysed)
        .map_err(|error| format!("paid successor condition: {error:?}"))?;
    f.batch.effects.push(OwnerCombatEffect {
        target: f.caster,
        sub_ordinal: 2,
        change: OwnerCombatChange::DispelParalysis,
    });
    Ok(f)
}

#[test]
fn healing_dispels_actual_paralysis_atomically_and_replay_preserves_successor() -> Result<(), String>
{
    let mut f = fixture_with_paralysis()?;
    assert_eq!(
        f.states
            .get(&f.runtime, f.caster, f.session)
            .ok_or("before")?
            .owned_conditions()
            .speed_delta(),
        -180
    );
    let staged = f
        .runtime
        .stage_spell_batch(&f.batch)
        .map_err(|error| format!("physical stage: {error:?}"))?;
    let proof = stage_player_batch(&f.runtime, &f.states, &f.batch, Some(f.next.clone()))
        .map_err(|error| format!("joined player preflight: {error:?}"))?;
    assert!(
        commit_owner_batch(&mut f.runtime, &mut f.states, staged, Some(proof))
            .map_err(|error| format!("joined owner commit: {error:?}"))?
            .applied
    );
    let after = f
        .states
        .get(&f.runtime, f.caster, f.session)
        .ok_or("after")?
        .clone();
    assert_eq!(after.vitals().health, 29);
    assert_eq!(after.owned_conditions().speed_delta(), 0);
    assert!(
        !after
            .owned_conditions()
            .instances()
            .iter()
            .any(|condition| condition.definition().condition_type()
                == oteryn_gameplay_domain::domain::condition::ConditionType::Paralysis)
    );
    let replay = f
        .runtime
        .stage_spell_batch(&f.batch)
        .map_err(|error| format!("retained batch: {error:?}"))?;
    assert!(
        !commit_owner_batch(&mut f.runtime, &mut f.states, replay, None)
            .map_err(|error| format!("exact replay: {error:?}"))?
            .applied
    );
    assert_eq!(f.states.get(&f.runtime, f.caster, f.session), Some(&after));
    Ok(())
}

#[test]
fn direct_spell_heal_cures_paralysis_without_a_separate_effect() -> Result<(), String> {
    let mut f = fixture_with_paralysis()?;
    f.batch
        .effects
        .retain(|effect| effect.change != OwnerCombatChange::DispelParalysis);
    let staged = f
        .runtime
        .stage_spell_batch(&f.batch)
        .map_err(|e| format!("{e:?}"))?;
    let proof = stage_player_batch(&f.runtime, &f.states, &f.batch, Some(f.next))
        .map_err(|e| format!("{e:?}"))?;
    let receipt = commit_owner_batch(&mut f.runtime, &mut f.states, staged, Some(proof))
        .map_err(|e| format!("{e:?}"))?;
    assert!(receipt.applied);
    let after = f
        .states
        .get(&f.runtime, f.caster, f.session)
        .ok_or("healed player")?;
    assert_eq!(after.vitals().health, 29);
    assert_eq!(after.owned_conditions().speed_delta(), 0);
    Ok(())
}

#[test]
fn refused_healing_preserves_paralysis_hp_and_payment() -> Result<(), String> {
    let mut f = fixture_with_paralysis()?;
    if let OwnerCombatChange::Heal { target_atom, .. } = &mut f.batch.effects[1].change {
        *target_atom = "actor:substituted".into();
    }
    let before = f
        .states
        .get(&f.runtime, f.caster, f.session)
        .ok_or("before")?
        .clone();
    let _staged = f
        .runtime
        .stage_spell_batch(&f.batch)
        .map_err(|error| format!("read-only stage: {error:?}"))?;
    assert!(stage_player_batch(&f.runtime, &f.states, &f.batch, Some(f.next.clone())).is_err());
    assert_eq!(f.states.get(&f.runtime, f.caster, f.session), Some(&before));
    assert_eq!(before.owned_conditions().speed_delta(), -180);
    assert_eq!(target_health(&f), 20);
    Ok(())
}

#[test]
fn floor_exhaust_spell_relocation_staging_commits_with_dispatch_batch() {
    use oteryn_gameplay_spell_rules::cast::{STAIRHOP_COOLDOWN_KEY, STAIRHOP_MICROS};
    let mut f = fixture();
    let now = SemanticTimeMicros::from_micros(100_000);
    let mut player = stage_player_batch(&f.runtime, &f.states, &f.batch, Some(f.next.clone()))
        .expect("dispatch player preflight");
    let before = f
        .states
        .get(&f.runtime, f.caster, f.session)
        .expect("state")
        .clone();
    player
        .stage_stairhop(&f.runtime, &f.states, f.caster, now)
        .expect("relocation exhaust stage");
    assert_eq!(
        f.states.get(&f.runtime, f.caster, f.session),
        Some(&before),
        "staging publishes nothing"
    );
    let physical = f
        .runtime
        .stage_spell_batch(&f.batch)
        .expect("physical stage");
    commit_owner_batch(&mut f.runtime, &mut f.states, physical, Some(player))
        .expect("real dispatch owner commit");
    assert_eq!(
        f.states
            .get(&f.runtime, f.caster, f.session)
            .expect("state")
            .cooldowns
            .group_ready_at(STAIRHOP_COOLDOWN_KEY),
        Some(SemanticTimeMicros::from_micros(100_000 + STAIRHOP_MICROS))
    );
}

#[test]
fn analyser_committed_combat_emits_applied_damage_and_healing_once() {
    use oteryn_protocol_oteryn::analyser::{AnalyserFact, AnalyserImpact, decode_analyser_facts};
    let mut f = fixture();
    assert_eq!(
        f.states.analyser.snapshot(f.caster, f.session, 1, None),
        Some(false)
    );
    let staged = f
        .runtime
        .stage_spell_batch(&f.batch)
        .expect("physical stage");
    let proof = stage_player_batch(&f.runtime, &f.states, &f.batch, Some(f.next.clone()))
        .expect("player stage");
    let receipt = commit_owner_batch(&mut f.runtime, &mut f.states, staged, Some(proof))
        .expect("real commit");
    assert!(receipt.applied);
    let facts = decode_analyser_facts(
        &f.states
            .analyser
            .next(f.caster, f.session, 1)
            .expect("live facts"),
    )
    .expect("typed");
    assert!(facts.iter().any(|fact| matches!(fact, AnalyserFact::Impact(AnalyserImpact::Damage { value, .. }) if value.get() == 3)));
    assert!(facts.iter().any(|fact| matches!(fact, AnalyserFact::Impact(AnalyserImpact::Healing(value)) if value.get() == 9)));
    let replay = f.runtime.stage_spell_batch(&f.batch).expect("replay stage");
    assert!(
        !commit_owner_batch(&mut f.runtime, &mut f.states, replay, None)
            .expect("replay")
            .applied
    );
    assert!(f.states.analyser.next(f.caster, f.session, 1).is_none());
}

#[test]
fn global_spell_leech_uses_pre_overkill_damage_and_does_not_replay() {
    let mut f = fixture();
    f.batch.effects.truncate(1);
    f.batch.effects[0].change = OwnerCombatChange::Damage {
        target_atom: "test:creature".into(),
        magnitude: 100,
    };
    assert_eq!(target_health(&f), 20);
    let before = f.next.vitals().health;
    let staged = f
        .runtime
        .stage_spell_batch(&f.batch)
        .expect("physical stage");
    let mut proof = stage_player_batch(&f.runtime, &f.states, &f.batch, Some(f.next.clone()))
        .expect("player stage");
    let inputs = vec![
        crate::gameplay_transport::item_spell_augments::leech_projection::Target {
            target: f.target,
            ordinal: 0,
            damage: Some(100),
            rates: (1_600, 0),
            affected: 1,
        },
    ];
    proof
        .stage_item_spell_leech(&f.runtime, &staged, &inputs, &[])
        .expect("leech stage");
    let receipt = commit_owner_batch(&mut f.runtime, &mut f.states, staged, Some(proof))
        .expect("joined commit");
    assert!(receipt.applied);
    assert_eq!(target_health(&f), 0);
    assert_eq!(
        f.states
            .get(&f.runtime, f.caster, f.session)
            .expect("caster")
            .vitals()
            .health,
        before + 16,
        "100 calculated damage leeches even when only 20 HP remained"
    );
    let after = f
        .states
        .get(&f.runtime, f.caster, f.session)
        .expect("caster")
        .clone();
    let replay = f
        .runtime
        .stage_spell_batch(&f.batch)
        .expect("receipt replay");
    assert!(
        !commit_owner_batch(&mut f.runtime, &mut f.states, replay, None)
            .expect("replay")
            .applied
    );
    assert_eq!(f.states.get(&f.runtime, f.caster, f.session), Some(&after));
}

fn global_leech_inputs(
    f: &Fixture,
    rates: (u32, u32),
) -> Vec<crate::gameplay_transport::item_spell_augments::leech_projection::Target> {
    crate::gameplay_transport::item_spell_augments::leech_projection::capture(
        &f.runtime,
        &f.states,
        &crate::content::charm_source::CanonicalCharmCatalogue::embedded().expect("catalogue"),
        &f.batch,
        rates,
        None,
        &oteryn_simulation_determinism::GameplayDecisionRoot::from_bytes([7; 32]),
        oteryn_simulation_determinism::DecisionOccurrenceId::from_bytes([8; 16]),
    )
    .expect("owner-qualified leech inputs")
}

#[test]
fn global_spell_leech_retains_pre_prey_damage_and_caps_at_caster_vitals() {
    for (damage, skill, expected) in [(100, 1600, 16), (100_000, 1600, 16_000)] {
        let mut f = fixture();
        f.batch.effects.truncate(1);
        f.batch.effects[0].change = OwnerCombatChange::Damage {
            target_atom: "test:creature".into(),
            magnitude: damage,
        };
        let inputs = global_leech_inputs(&f, (skill, 0));
        assert_eq!(
            inputs[0].damage,
            Some(u32::try_from(damage).expect("positive"))
        );
        if let OwnerCombatChange::Damage { magnitude, .. } = &mut f.batch.effects[0].change {
            *magnitude = crate::gameplay_transport::prey::damage(*magnitude, 25);
        }
        let before = f.next.vitals().health;
        let staged = f
            .runtime
            .stage_spell_batch(&f.batch)
            .expect("physical stage");
        let mut proof = stage_player_batch(&f.runtime, &f.states, &f.batch, Some(f.next.clone()))
            .expect("player stage");
        proof
            .stage_item_spell_leech(&f.runtime, &staged, &inputs, &[])
            .expect("leech stage");
        let receipt = commit_owner_batch(&mut f.runtime, &mut f.states, staged, Some(proof))
            .expect("joined commit");
        assert!(receipt.applied);
        assert_eq!(
            f.states
                .get(&f.runtime, f.caster, f.session)
                .expect("caster")
                .vitals()
                .health,
            (before + expected).min(f.next.vitals().max_health),
            "Damage Prey is excluded and max HP is respected"
        );
    }
}

#[test]
fn global_spell_leech_qualified_zero_damage_target_remains_in_denominator() {
    let mut f = fixture_with_capacity(3);
    f.batch.effects.truncate(1);
    f.batch.effects[0].change = OwnerCombatChange::Damage {
        target_atom: "test:creature".into(),
        magnitude: 100,
    };
    let zero = f
        .runtime
        .admit_test_creature(MovementLocalPosition {
            x: 12,
            y: 10,
            floor: 7,
        })
        .expect("second creature");
    // Production obtains this count from the qualified magnitude plan. The
    // physical batch omits the immune target, as lower_native requires.
    let mut inputs = global_leech_inputs(&f, (1600, 0));
    inputs[0].affected = 2;
    let before = f.next.vitals().health;
    let staged = f
        .runtime
        .stage_spell_batch(&f.batch)
        .expect("physical stage");
    let mut proof = stage_player_batch(&f.runtime, &f.states, &f.batch, Some(f.next.clone()))
        .expect("player stage");
    proof
        .stage_item_spell_leech(&f.runtime, &staged, &inputs, &[])
        .expect("leech stage");
    commit_owner_batch(&mut f.runtime, &mut f.states, staged, Some(proof)).expect("joined commit");
    assert_eq!(
        f.states
            .get(&f.runtime, f.caster, f.session)
            .expect("caster")
            .vitals()
            .health,
        before + 9
    );
    assert_eq!(
        f.runtime
            .creature_combat_facts(zero, 100)
            .expect("zero victim")
            .health,
        20
    );
}

#[test]
fn global_spell_leech_stale_player_aborts_damage_and_gain_together() {
    let mut f = fixture();
    f.batch.effects.truncate(1);
    f.batch.effects[0].change = OwnerCombatChange::Damage {
        target_atom: "test:creature".into(),
        magnitude: 100,
    };
    let inputs = global_leech_inputs(&f, (1600, 1600));
    let staged = f
        .runtime
        .stage_spell_batch(&f.batch)
        .expect("physical stage");
    let mut proof = stage_player_batch(&f.runtime, &f.states, &f.batch, Some(f.next.clone()))
        .expect("player stage");
    proof
        .stage_item_spell_leech(&f.runtime, &staged, &inputs, &[])
        .expect("leech stage");
    f.states
        .get_mut(&f.runtime, f.caster, f.session)
        .expect("caster")
        .advance_batch_revision()
        .expect("independent owner write");
    let before = f
        .states
        .get(&f.runtime, f.caster, f.session)
        .expect("caster")
        .clone();
    assert!(matches!(
        commit_owner_batch(&mut f.runtime, &mut f.states, staged, Some(proof)),
        Err(Error::SnapshotChanged)
    ));
    assert_eq!(target_health(&f), 20);
    assert_eq!(f.states.get(&f.runtime, f.caster, f.session), Some(&before));
}

#[test]
fn global_spell_leech_projection_retains_basis_without_changing_source_binding() {
    let mut f = fixture();
    let binding = f.batch.binding.clone();
    let inputs = global_leech_inputs(&f, (1600, 800));
    assert_eq!(
        f.batch.binding, binding,
        "deferred parent binding is unchanged"
    );
    assert_eq!(inputs[0].damage, Some(3));
    assert_eq!(inputs[0].rates, (1600, 800));
    assert_eq!(inputs[0].affected, 1);
    f.batch.effects[0].change = OwnerCombatChange::Damage {
        target_atom: "test:creature".into(),
        magnitude: 100,
    };
    let retained = inputs.clone();
    assert_eq!(
        retained[0].damage,
        Some(3),
        "a retained attempt does not reread mutated damage"
    );
    assert_eq!(retained[0].rates, (1600, 800));
}

#[test]
fn global_spell_leech_real_charm_owner_adds_only_the_assigned_race_bonus() {
    use crate::content::creature_policy::{
        CompiledCreaturePolicies, CompiledCreaturePolicy, CreatureExactRatio, CreatureFlags,
    };
    use crate::domain::charm::{BestiaryRaceKey, CharmKey, CharmStage};
    use crate::durability::charm_state::{CharacterCharmState, CombatCharmState};
    let mut f = fixture_with_position_context(3, true);
    let policy = |key: &str| CompiledCreaturePolicy {
        definition_key: key.into(),
        definition_revision: "test:leech".into(),
        display_name: key.into(),
        maximum_health: 20,
        forge_difficulty: None,
        base_speed: 100,
        outfit_look_type: 1,
        object_look_type: None,
        summonable: false,
        convinceable: false,
        mana_cost: None,
        is_familiar: false,
        preferred_distance: Some(1),
        reward_boss: Some(false),
        blocked_by_nearby_players: false,
        condition_immunities: vec![],
        defense: Some(0),
        armor: Some(0),
        mitigation: Some(CreatureExactRatio {
            numerator: 0,
            denominator: 1,
        }),
        resistances: vec![],
        damage_immunities: vec![],
        healing_from_damage: vec![],
        flags: CreatureFlags {
            attackable: true,
            illusionable: false,
            health_hidden: false,
        },
    };
    f.runtime
        .install_companion_policies(
            CompiledCreaturePolicies::from_active_artifact(
                f.runtime.content_pin().server_artifact_digest(),
                vec![policy("oteryn:creature.rat"), policy("oteryn:creature.orc")],
            )
            .expect("policies"),
        )
        .expect("content-bound installation");
    f.runtime
        .install_creature_policy(f.target, "oteryn:creature.rat")
        .expect("rat identity");
    let other = f
        .runtime
        .admit_pinned_test_creature(MovementLocalPosition {
            x: 12,
            y: 10,
            floor: 7,
        })
        .expect("other target");
    f.runtime
        .install_creature_policy(other, "oteryn:creature.orc")
        .expect("orc identity");
    f.runtime
        .bind_attacker_lease(
            f.caster,
            f.session,
            crate::foundation::CharacterLease::new(f.batch.attacker, 1).expect("lease"),
        )
        .expect("real character binding");
    let key = CharmKey::new("oteryn:charm.voids_call").expect("key");
    assert!(
        f.states.install_charm_state(
            &f.runtime,
            f.caster,
            f.session,
            CombatCharmState::new(
                crate::domain::CharacterId::from_bytes(*f.batch.attacker.as_bytes())
                    .expect("character"),
                CharacterCharmState {
                    unlocks: [(key.clone(), CharmStage::new(3).expect("stage"))].into(),
                    assignments: [(
                        key,
                        BestiaryRaceKey::new("oteryn:creature.rat").expect("race")
                    )]
                    .into(),
                },
            )
        )
    );
    f.batch.effects.truncate(1);
    f.batch.effects[0].change = OwnerCombatChange::Damage {
        target_atom: "test:creature".into(),
        magnitude: 100,
    };
    f.batch.effects.push(OwnerCombatEffect {
        target: other,
        sub_ordinal: 1,
        change: OwnerCombatChange::Damage {
            target_atom: "test:creature".into(),
            magnitude: 100,
        },
    });
    let inputs = global_leech_inputs(&f, (0, 1600));
    assert_eq!(
        inputs.iter().map(|input| input.rates).collect::<Vec<_>>(),
        vec![(0, 1760), (0, 1600)]
    );
    assert!(
        inputs
            .iter()
            .all(|input| input.affected == 2 && input.damage == Some(100))
    );
    assert!(
        global_leech_inputs(&f, (0, 0))
            .iter()
            .all(|input| input.rates == (0, 0)),
        "Void's Call augments rather than creates the ordinary mana-leech skill"
    );
    let catalogue: serde_json::Value = serde_json::from_slice(include_bytes!(
        "../../../../../content/abilities/definitions/player-spells.json"
    ))
    .expect("registered spell catalogue");
    let echo = catalogue["bundles"]
        .as_array()
        .expect("spell bundles")
        .iter()
        .find(|entry| entry["bundle"]["spell"]["name"] == "Death Echo")
        .expect("Death Echo");
    let parent_binding = std::mem::replace(
        &mut f.batch.binding,
        serde_json::to_vec(&serde_json::json!({
            "delayed_strike_due": true,
            "spell": echo["bundle"]["spell"]
        }))
        .expect("due binding"),
    );
    let cast_anchor = f.batch.anchor.take();
    let echo_inputs = global_leech_inputs(&f, (0, 1600));
    assert_eq!(
        echo_inputs
            .iter()
            .map(|input| input.rates)
            .collect::<Vec<_>>(),
        vec![(0, 1600), (0, 1600)],
        "Death Echo's due hit keeps ordinary leech and suppresses the assigned Charm"
    );
    f.batch.binding = parent_binding;
    f.batch.anchor = cast_anchor;
    let before = f.next.vitals();
    let staged = f
        .runtime
        .stage_spell_batch(&f.batch)
        .expect("physical stage");
    let mut proof = stage_player_batch(&f.runtime, &f.states, &f.batch, Some(f.next.clone()))
        .expect("player stage");
    proof
        .stage_item_spell_leech(&f.runtime, &staged, &inputs, &[])
        .expect("leech stage");
    commit_owner_batch(&mut f.runtime, &mut f.states, staged, Some(proof)).expect("joined commit");
    let after = f
        .states
        .get(&f.runtime, f.caster, f.session)
        .expect("caster")
        .vitals();
    assert_eq!(
        after.mana,
        (before.mana + 19).min(before.max_mana),
        "ceil(9.68)+ceil(8.8), no bonus on the orc"
    );
    assert_eq!(
        after.health, before.health,
        "Void's Call grants no HP leech"
    );
}

/// The committed check of a batch whose transaction ran without the Channel guards.
fn check_committed(
    f: &Fixture,
    staged: &StagedSpellBatch,
    proof: &PlayerBatchPreflight,
) -> Result<CheckedOwnerBatch, Error> {
    check_committed_owner_batch(&f.runtime, &f.states, staged, Some(proof))
}

#[test]
fn committed_batch_installs_after_another_login_moved_the_player_entry() {
    let mut f = fixture();
    let mut staged = f.runtime.stage_spell_batch(&f.batch).expect("stage");
    let proof = stage_player_batch(&f.runtime, &f.states, &f.batch, Some(f.next.clone()))
        .expect("player stage");
    f.runtime.reserve_spell_batch(&mut staged).expect("reserve");
    let (_, session, neighbour) = f.states.actors[0].clone();
    f.states
        .actors
        .insert(0, (f.target, session, neighbour.clone()));

    let checked = check_committed(&f, &staged, &proof).expect("committed batch is current");
    let receipt = install_owner_batch(&mut f.runtime, &mut f.states, staged, Some(proof), checked);

    assert!(receipt.applied);
    assert_eq!(f.states.actors[0].2, neighbour);
    assert_ne!(f.states.actors[1].2, neighbour);
    assert_eq!(target_health(&f), 17);
}

#[test]
fn committed_batch_keeps_the_shielding_it_was_resolved_with() {
    let mut f = fixture();
    let mut staged = f.runtime.stage_spell_batch(&f.batch).expect("stage");
    let mut proof = stage_player_batch(&f.runtime, &f.states, &f.batch, Some(f.next.clone()))
        .expect("player stage");
    f.runtime.reserve_spell_batch(&mut staged).expect("reserve");
    proof.wheel_shielding.push((f.caster, u32::MAX));

    assert!(matches!(
        check_owner_batch(&f.runtime, &f.states, &staged, Some(&proof)),
        Err(Error::SnapshotChanged)
    ));
    assert!(check_committed(&f, &staged, &proof).is_ok());
}

#[test]
fn player_state_of_an_unresolved_batch_is_not_replaced() {
    let mut f = fixture();
    let mut staged = f.runtime.stage_spell_batch(&f.batch).expect("stage");
    let before = f
        .states
        .get(&f.runtime, f.caster, f.session)
        .expect("before")
        .clone();
    f.runtime.reserve_spell_batch(&mut staged).expect("reserve");

    assert!(
        !f.states
            .commit(&f.runtime, f.caster, f.session, f.next.clone())
    );
    assert_eq!(f.states.get(&f.runtime, f.caster, f.session), Some(&before));
}
