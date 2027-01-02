#![allow(clippy::expect_used, clippy::unwrap_used)]
use super::super::runtime_actor_spell_types::{
    OwnerCombatBatch, OwnerCombatChange, OwnerCombatEffect, SpellAnchor, SpellOccurrenceBinding,
};
use super::*;

fn uuid(tag: u8) -> [u8; 16] {
    [1, 0x90, 0, 0, 0, tag, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, tag]
}
fn position(x: i32) -> MovementLocalPosition {
    MovementLocalPosition { x, y: 10, floor: 7 }
}

struct Fixture {
    runtime: ChannelRuntimeV1,
    caster: ExactActorRef,
    targets: Vec<ExactActorRef>,
    session: GameSessionId,
}
fn fixture(generation: u64) -> Fixture {
    fixture_with_position(generation, false)
}
fn fixture_with_position(generation: u64, at_entry: bool) -> Fixture {
    let world =
        oteryn_gameplay_foundation::foundation::WorldId::decode(&uuid(0x40)).expect("world");
    let mut runtime = ChannelRuntimeV1::from_committed_assignment(
        world,
        oteryn_gameplay_foundation::foundation::ChannelId::decode(&uuid(0x41)).expect("channel"),
        oteryn_gameplay_foundation::foundation::NodeId::decode(&uuid(0x42)).expect("node"),
        1,
        generation,
        1,
        "runtime-scope-assignment:1",
        4,
        oteryn_gameplay_content::content::channel_content_pin::ChannelContentPin::test(world),
    )
    .expect("real runtime");
    let session = oteryn_gameplay_foundation::foundation::GameSessionId::decode(&uuid(0x21))
        .expect("session");
    let reservation = runtime.reserve_fresh_session(session).expect("reserve");
    let caster = runtime.commit_fresh_session(reservation).expect("commit");
    if at_entry {
        runtime
            .initialize_first_entry_position(caster)
            .expect("actual pinned entry");
    } else {
        runtime
            .initialize_movement_test_position(caster, position(10))
            .expect("position");
    }
    let targets = (11..14)
        .map(|x| {
            (if at_entry {
                runtime.admit_pinned_test_creature(position(x))
            } else {
                runtime.admit_test_creature(position(x))
            })
            .expect("real creature")
        })
        .collect();
    Fixture {
        runtime,
        caster,
        targets,
        session,
    }
}
fn batch(f: &Fixture, sequence: u64, effects: Vec<OwnerCombatEffect>) -> OwnerCombatBatch {
    OwnerCombatBatch {
        caster: f.caster,
        attacker: oteryn_gameplay_foundation::foundation::CharacterId::decode(&uuid(0x22))
            .expect("character"),
        current_lease_generation: 1,
        command: oteryn_gameplay_foundation::foundation::CommandRef::new(
            f.session,
            oteryn_gameplay_foundation::foundation::CommandId::new(sequence).expect("command"),
        ),
        occurrence: SpellOccurrenceBinding {
            id: "spell-batch:qualified".into(),
            revisions: ["rules:1", "content:1", "world:1", "formula:1", "sim:1"].map(str::to_owned),
        },
        binding: b"source-qualified:recipe-sha256".to_vec(),
        anchor: None,
        now_us: None,
        now_ms: 100,
        effects,
        deferred: None,
    }
}
fn damage(target: ExactActorRef, ordinal: u16, magnitude: i64) -> OwnerCombatEffect {
    OwnerCombatEffect {
        target,
        sub_ordinal: ordinal,
        change: OwnerCombatChange::Damage {
            target_atom: "test:creature".into(),
            magnitude,
        },
    }
}
fn health(f: &Fixture, index: usize) -> i64 {
    f.runtime
        .creature_combat_facts(f.targets[index], 100)
        .expect("physical facts")
        .health
}

#[test]
fn three_effect_candidate_stages_real_slots_and_one_commit_installs_all() {
    let mut f = fixture(1);
    let b = batch(
        &f,
        1,
        f.targets
            .iter()
            .enumerate()
            .map(|(i, target)| damage(*target, i as u16, 3))
            .collect(),
    );
    let staged = f
        .runtime
        .stage_spell_batch(&b)
        .expect("candidate stage beyond old Ability cap");
    assert_eq!((health(&f, 0), health(&f, 1), health(&f, 2)), (20, 20, 20));
    let receipt = f
        .runtime
        .commit_spell_batch(staged)
        .expect("atomic physical replacement");
    assert!(receipt.applied);
    assert_eq!(receipt.effects.len(), 3);
    assert_eq!((health(&f, 0), health(&f, 1), health(&f, 2)), (17, 17, 17));
    let replay = f
        .runtime
        .stage_spell_batch(&b)
        .expect("whole-command replay");
    assert!(
        !f.runtime
            .commit_spell_batch(replay)
            .expect("original receipt")
            .applied
    );
    assert_eq!(health(&f, 0), 17);
}

#[test]
fn original_typed_batch_retention_survives_lethal_targets_and_is_not_an_alias() {
    let mut f = fixture(1);
    // Nonzero global hit ordinal is still whole-cast phase0, not a deferred timer phase.
    let original = batch(&f, 1, vec![damage(f.targets[0], 7, 20)]);
    assert!(
        f.runtime
            .retained_spell_batch(f.caster, original.attacker, 1, original.command)
            .unwrap()
            .is_none()
    );
    assert_eq!(
        f.runtime.creature_spell_target_atom(f.targets[0]).unwrap(),
        "test:creature"
    );
    let staged = f.runtime.stage_spell_batch(&original).unwrap();
    assert!(f.runtime.commit_spell_batch(staged).unwrap().applied);
    let mut retained = f
        .runtime
        .retained_spell_batch(f.caster, original.attacker, 1, original.command)
        .unwrap()
        .unwrap();
    assert_eq!(retained, original);
    // Caller data cannot edit the physical owner's retained canonical input.
    retained.binding.push(b'!');
    assert!(matches!(
        f.runtime.stage_spell_batch(&retained),
        Err(Error::CommandConflict)
    ));
    let retained = f
        .runtime
        .retained_spell_batch(f.caster, original.attacker, 1, original.command)
        .unwrap()
        .unwrap();
    assert_eq!(retained, original);
    let replay = f.runtime.stage_spell_batch(&retained).unwrap();
    assert!(!f.runtime.commit_spell_batch(replay).unwrap().applied);
    assert!(
        f.runtime
            .retained_spell_batch(
                f.caster,
                oteryn_gameplay_foundation::foundation::CharacterId::decode(&uuid(0x24)).unwrap(),
                1,
                original.command
            )
            .is_err()
    );
    assert!(
        f.runtime
            .retained_spell_batch(f.caster, original.attacker, 2, original.command)
            .is_err()
    );
}

#[test]
fn failed_last_effect_does_not_write_earlier_staged_damage_or_caster_receipt() {
    let mut f = fixture(1);
    let mut b = batch(
        &f,
        1,
        vec![damage(f.targets[0], 0, 3), damage(f.targets[1], 1, -1)],
    );
    assert!(matches!(
        f.runtime.stage_spell_batch(&b),
        Err(Error::Owner(
            oteryn_gameplay_domain::domain::carrier_values::CarrierError::InvalidDamage
        ))
    ));
    assert_eq!((health(&f, 0), health(&f, 1)), (20, 20));
    b.effects[1] = damage(f.targets[1], 1, 3);
    let staged = f
        .runtime
        .stage_spell_batch(&b)
        .expect("same command still uncommitted");
    assert!(
        f.runtime
            .commit_spell_batch(staged)
            .expect("commit")
            .applied
    );
    assert_eq!((health(&f, 0), health(&f, 1)), (17, 17));
}

#[test]
fn change_between_stage_and_commit_rejects_entire_replacement_group() {
    let mut f = fixture(1);
    let b = batch(
        &f,
        1,
        vec![damage(f.targets[0], 0, 3), damage(f.targets[1], 1, 3)],
    );
    let staged = f.runtime.stage_spell_batch(&b).expect("stage");
    f.runtime
        .validate_staged_spell_batch(&staged)
        .expect("actual slots still unchanged before durable work");
    f.runtime
        .borrow_exact_actor_commit()
        .commit_damage(
            f.targets[0],
            OwnerDamageCommand {
                target: b"test:creature",
                occurrence: b"independent-owner-hit",
                binding: b"independent-owner-hit\0qualified",
                damage: 7,
            },
        )
        .expect("independent actual mutation");
    assert_eq!(
        f.runtime.validate_staged_spell_batch(&staged),
        Err(Error::SnapshotChanged)
    );
    assert_eq!((health(&f, 0), health(&f, 1)), (13, 20));
    assert_eq!(
        f.runtime.commit_spell_batch(staged),
        Err(Error::SnapshotChanged)
    );
    assert_eq!((health(&f, 0), health(&f, 1)), (13, 20));
}

#[test]
fn pending_source_reserves_all_actual_touched_slots_and_only_original_batch_can_finish() {
    let mut f = fixture(1);
    let original = batch(
        &f,
        1,
        vec![damage(f.targets[0], 0, 3), damage(f.targets[1], 1, 4)],
    );
    let mut staged = f.runtime.stage_spell_batch(&original).unwrap();
    f.runtime.reserve_spell_batch(&mut staged).unwrap();
    for actor in [f.caster, f.targets[0], f.targets[1]] {
        assert!(f.runtime.actor_spell_reserved(actor));
        assert_eq!(
            f.runtime.assert_actor_spell_unreserved(actor),
            Err(oteryn_gameplay_domain::domain::carrier_values::CarrierError::PlanConflict)
        );
    }
    assert!(!f.runtime.actor_spell_reserved(f.targets[2]));
    // An unrelated actual creature can change during a retained unknown outcome.
    // The original source stage compares only affected reserved slots, not a global census.
    f.runtime
        .borrow_exact_actor_commit()
        .commit_damage(
            f.targets[2],
            OwnerDamageCommand {
                target: b"test:creature",
                occurrence: b"independent-unrelated-owner-hit",
                binding: b"independent-unrelated-owner-hit\0qualified",
                damage: 5,
            },
        )
        .expect("unrelated actual mutation remains available");
    f.runtime
        .validate_staged_spell_batch(&staged)
        .expect("affected originals still exact");
    assert_eq!(health(&f, 2), 15);
    let competing = batch(&f, 2, vec![damage(f.targets[0], 0, 1)]);
    assert!(matches!(
        f.runtime.stage_spell_batch(&competing),
        Err(Error::SnapshotChanged)
    ));
    assert_eq!((health(&f, 0), health(&f, 1)), (20, 20));
    // Dropping and rebuilding a data proof retains actual owner reservations.
    drop(staged);
    let retry = f.runtime.stage_spell_batch(&original).unwrap();
    assert!(f.runtime.commit_spell_batch(retry).unwrap().applied);
    assert_eq!((health(&f, 0), health(&f, 1), health(&f, 2)), (17, 16, 15));
    for actor in [f.caster, f.targets[0], f.targets[1]] {
        assert!(!f.runtime.actor_spell_reserved(actor));
    }
    let replay = f.runtime.stage_spell_batch(&original).unwrap();
    assert!(!f.runtime.commit_spell_batch(replay).unwrap().applied);
    let mut stale = f.targets[0];
    stale.0.actor_local_generation = ActorLocalGeneration(stale.0.actor_local_generation.0 + 1);
    assert!(f.runtime.actor_spell_reserved(stale));
    assert_eq!(
        f.runtime.assert_actor_spell_unreserved(stale),
        Err(oteryn_gameplay_domain::domain::carrier_values::CarrierError::StaleActorGeneration)
    );
}

#[test]
fn same_command_cannot_change_target_magnitude_source_or_payment() {
    let mut f = fixture(1);
    let b = batch(&f, 1, vec![damage(f.targets[0], 0, 3)]);
    let staged = f.runtime.stage_spell_batch(&b).expect("stage");
    f.runtime.commit_spell_batch(staged).expect("commit");
    for change in 0..4 {
        let mut changed = b.clone();
        match change {
            0 => changed.effects[0] = damage(f.targets[0], 0, 4),
            1 => changed.effects[0].target = f.targets[1],
            2 => changed.binding.push(99),
            _ => {
                changed.anchor = Some(SpellAnchor {
                    expected_revision: 1,
                    next_revision: 2,
                    paid_mana: 50,
                    paid_soul: 0,
                    cooldown_deadlines: vec![],
                })
            }
        }
        assert!(matches!(
            f.runtime.stage_spell_batch(&changed),
            Err(Error::CommandConflict)
        ));
    }
    assert_eq!((health(&f, 0), health(&f, 1)), (17, 20));
}

#[test]
fn actual_creature_heal_uses_authored_maximum_and_replays_without_more_health() {
    let mut f = fixture(1);
    let b = batch(&f, 1, vec![damage(f.targets[0], 0, 9)]);
    let staged = f.runtime.stage_spell_batch(&b).expect("stage");
    f.runtime.commit_spell_batch(staged).expect("damage");
    let heal = batch(
        &f,
        2,
        vec![OwnerCombatEffect {
            target: f.targets[0],
            sub_ordinal: 0,
            change: OwnerCombatChange::Heal {
                target_atom: "test:creature".into(),
                magnitude: 100,
            },
        }],
    );
    let staged = f.runtime.stage_spell_batch(&heal).expect("heal stage");
    let receipt = f.runtime.commit_spell_batch(staged).expect("heal");
    let hp = receipt.effects[0].health.expect("actual HP receipt");
    assert_eq!((hp.health_before, hp.health_after), (11, 20));
    assert_eq!(
        f.runtime
            .creature_combat_facts(f.targets[0], 100)
            .expect("max")
            .maximum_health,
        20
    );
    let replay = f.runtime.stage_spell_batch(&heal).expect("replay");
    assert!(
        !f.runtime
            .commit_spell_batch(replay)
            .expect("no extra heal")
            .applied
    );
}

#[test]
fn actor_ai_override_is_physical_state_and_deadlines_gate_actual_owner_reads() {
    let mut f = fixture(1);
    let b = batch(
        &f,
        1,
        vec![OwnerCombatEffect {
            target: f.targets[0],
            sub_ordinal: 0,
            change: OwnerCombatChange::MonsterAi(MonsterAiState {
                forced_distance: Some((1, 8100)),
                challenged_to: Some((f.caster, 6100)),
            }),
        }],
    );
    let staged = f.runtime.stage_spell_batch(&b).expect("AI stage");
    f.runtime.commit_spell_batch(staged).expect("AI commit");
    let active = f
        .runtime
        .creature_combat_facts(f.targets[0], 6099)
        .expect("active")
        .monster_ai
        .expect("AI");
    assert_eq!(active.challenged_to, Some((f.caster, 6100)));
    let expired = f
        .runtime
        .creature_combat_facts(f.targets[0], 6100)
        .expect("expiry")
        .monster_ai
        .expect("AI");
    assert_eq!(expired.challenged_to, None);
    assert_eq!(expired.forced_distance, Some((1, 8100)));
}

#[test]
fn player_health_and_anchor_require_the_real_player_owner_preflight() {
    let mut f = fixture(1);
    let b = batch(
        &f,
        1,
        vec![OwnerCombatEffect {
            target: f.caster,
            sub_ordinal: 0,
            change: OwnerCombatChange::Heal {
                target_atom: "actor:player-owner".to_owned(),
                magnitude: 7,
            },
        }],
    );
    let staged = f
        .runtime
        .stage_spell_batch(&b)
        .expect("route existing player owner");
    assert_eq!(staged.player_effects().len(), 1);
    assert_eq!(
        f.runtime.commit_spell_batch(staged),
        Err(Error::PlayerVitalsOwnerRequired)
    );
    let real = batch(&f, 1, vec![damage(f.targets[0], 0, 3)]);
    let staged = f
        .runtime
        .stage_spell_batch(&real)
        .expect("no phantom consumed-command receipt");
    assert_eq!(
        f.runtime
            .commit_spell_batch(staged)
            .expect("actual commit")
            .effects[0]
            .health
            .expect("HP")
            .health_before,
        20
    );
}

#[test]
fn stale_target_and_replaced_namespace_reject_without_any_slot_mutation() {
    let mut f = fixture(1);
    let b = batch(
        &f,
        1,
        vec![damage(f.targets[0], 0, 3), damage(f.targets[1], 1, 3)],
    );
    let staged = f.runtime.stage_spell_batch(&b).expect("stage");
    f.runtime.remove_test_actor(f.targets[1]).expect("despawn");
    assert_eq!(
        f.runtime.commit_spell_batch(staged),
        Err(Error::SnapshotChanged)
    );
    assert_eq!(health(&f, 0), 20);
    let newer = fixture(2);
    assert!(matches!(
        newer.runtime.stage_spell_batch(&b),
        Err(Error::Owner(
            oteryn_gameplay_domain::domain::carrier_values::CarrierError::WrongScope
        ))
    ));
}

#[test]
fn player_session_lookup_requires_actual_current_control_and_pinned_position_context() {
    let mut f = fixture_with_position(1, true);
    let (actor, position) = f
        .runtime
        .positioned_player_for_session(f.session)
        .expect("owner read")
        .expect("committed actual entry");
    assert_eq!(actor, f.caster);
    assert_eq!(position.context(), f.runtime.pinned_movement_context());
    let absent = oteryn_gameplay_foundation::foundation::GameSessionId::decode(&uuid(0x25))
        .expect("different session");
    assert_eq!(
        f.runtime
            .positioned_player_for_session(absent)
            .expect("bounded lookup"),
        None
    );
    f.runtime
        .record_control_loss(
            f.caster,
            f.session,
            ControlLossMark {
                epoch: 1,
                grace_deadline: 500,
            },
        )
        .expect("actual durable loss mirror");
    assert_eq!(
        f.runtime
            .positioned_player_for_session(f.session)
            .expect("uncontrolled read"),
        None
    );
    let wrong_context = fixture(1);
    assert_eq!(
        wrong_context
            .runtime
            .positioned_player_for_session(wrong_context.session),
        Err(oteryn_gameplay_domain::domain::carrier_values::CarrierError::PositionContextMismatch)
    );
}

#[test]
fn candidate_ordinal_ceiling_and_evicted_command_replay_fail_before_mutation() {
    let mut f = fixture(1);
    let too_far = batch(&f, 1, vec![damage(f.targets[0], MAX_EFFECTS as u16, 1)]);
    assert!(matches!(
        f.runtime.stage_spell_batch(&too_far),
        Err(Error::InvalidBatch)
    ));
    assert_eq!(health(&f, 0), 20);
    for sequence in 1..=17 {
        let b = batch(&f, sequence, vec![damage(f.targets[0], 255, 1)]);
        let staged = f
            .runtime
            .stage_spell_batch(&b)
            .expect("last legal candidate ordinal");
        f.runtime
            .commit_spell_batch(staged)
            .expect("physical damage");
    }
    assert_eq!(health(&f, 0), 3);
    let evicted = batch(&f, 1, vec![damage(f.targets[0], 255, 1)]);
    assert!(matches!(
        f.runtime.stage_spell_batch(&evicted),
        Err(Error::StaleCommand)
    ));
    assert_eq!(health(&f, 0), 3);
}

#[test]
fn committed_timer_phase_survives_control_loss_but_new_or_substituted_input_does_not() {
    use super::super::runtime_actor_spell_types::DeferredCommitAuthority;
    let mut f = fixture(1);
    let original = batch(&f, 1, vec![damage(f.targets[0], 0, 2)]);
    let staged = f
        .runtime
        .stage_spell_batch(&original)
        .expect("original cast");
    assert!(f.runtime.commit_spell_batch(staged).unwrap().applied);
    assert_eq!(health(&f, 0), 18);

    let mut due = original.clone();
    due.now_ms = 200;
    due.binding = b"source-qualified:recipe-sha256:due-phase-1".to_vec();
    due.effects = vec![damage(f.targets[0], 1, 2)];
    let stamp = f
        .runtime
        .issue_owner_work()
        .expect("real current owner work");
    let binding = f.runtime.binding();
    let scope = oteryn_gameplay_foundation::foundation::RuntimeScopeRefV1::channel(
        binding.world_id(),
        binding.channel_id().expect("Channel fixture"),
    );
    due.deferred = Some(
        DeferredCommitAuthority::from_due(
            f.runtime.owner_fence().unwrap(),
            scope,
            binding.scope_generation(),
            stamp,
            1,
            1,
            original.binding.clone(),
            &due,
        )
        .expect("owner-issued immutable deferred token"),
    );
    f.runtime
        .record_control_loss(
            f.caster,
            f.session,
            ControlLossMark {
                epoch: 1,
                grace_deadline: 500,
            },
        )
        .expect("actual same-actor loss");

    let fresh = batch(&f, 2, vec![damage(f.targets[0], 0, 3)]);
    assert!(matches!(
        f.runtime.stage_spell_batch(&fresh),
        Err(Error::InvalidBatch)
    ));
    let mut unsealed = due.clone();
    unsealed.deferred = None;
    assert!(matches!(
        f.runtime.stage_spell_batch(&unsealed),
        Err(Error::InvalidBatch)
    ));
    let mut substituted = due.clone();
    substituted.effects[0] = damage(f.targets[0], 1, 3);
    assert!(matches!(
        f.runtime.stage_spell_batch(&substituted),
        Err(Error::InvalidBatch)
    ));
    let mut zero_phase = unsealed.clone();
    zero_phase.deferred = Some(
        DeferredCommitAuthority::from_due(
            f.runtime.owner_fence().unwrap(),
            scope,
            binding.scope_generation(),
            stamp,
            0,
            1,
            original.binding.clone(),
            &zero_phase,
        )
        .unwrap(),
    );
    assert!(matches!(
        f.runtime.stage_spell_batch(&zero_phase),
        Err(Error::InvalidBatch)
    ));
    let mut foreign_session = due.clone();
    foreign_session.command = oteryn_gameplay_foundation::foundation::CommandRef::new(
        oteryn_gameplay_foundation::foundation::GameSessionId::decode(&uuid(0x25)).unwrap(),
        foreign_session.command.command_id(),
    );
    assert!(f.runtime.stage_spell_batch(&foreign_session).is_err());
    assert_eq!(health(&f, 0), 18);

    let staged = f
        .runtime
        .stage_spell_batch(&due)
        .expect("already committed timer history");
    assert!(f.runtime.commit_spell_batch(staged).unwrap().applied);
    assert_eq!(health(&f, 0), 16);
    let replay = f
        .runtime
        .stage_spell_batch(&due)
        .expect("original deferred receipt");
    assert!(!f.runtime.commit_spell_batch(replay).unwrap().applied);
    assert_eq!(health(&f, 0), 16);
    assert!(
        f.runtime
            .player_control_facts(f.caster, f.session)
            .unwrap()
            .control_loss
            .is_some()
    );

    f.runtime
        .restore_control_after_committed_reentry(f.caster, f.session, 1, 1_000)
        .expect("same-actor committed reentry");
    assert_eq!(
        f.runtime
            .current_player_reentry_protection(f.caster, f.session, 1_000),
        Ok(true)
    );
    let replay = f
        .runtime
        .stage_spell_batch(&due)
        .expect("retry during reentry protection");
    assert!(!f.runtime.commit_spell_batch(replay).unwrap().applied);
    f.runtime.retire_owner_cycle();
    assert!(f.runtime.stage_spell_batch(&due).is_err());
}

#[test]
fn real_assignment_owner_issues_scoped_work_and_retirement_refuses_staged_mutation() {
    let mut f = fixture(1);
    let stamp = f
        .runtime
        .issue_owner_work()
        .expect("independently committed assignment");
    assert!(
        f.runtime
            .owner_fence()
            .expect("current actual owner")
            .accepts_stamp(stamp)
    );
    let other_world =
        oteryn_gameplay_foundation::foundation::WorldId::decode(&uuid(0x50)).expect("other world");
    let mut other = ChannelRuntimeV1::from_committed_assignment(
        other_world,
        oteryn_gameplay_foundation::foundation::ChannelId::decode(&uuid(0x51))
            .expect("other channel"),
        oteryn_gameplay_foundation::foundation::NodeId::decode(&uuid(0x52)).expect("node"),
        1,
        1,
        1,
        "runtime-scope-assignment:1",
        4,
        oteryn_gameplay_content::content::channel_content_pin::ChannelContentPin::test(other_world),
    )
    .expect("independent same-generation owner");
    let foreign_stamp = other.issue_owner_work().expect("foreign owner work");
    assert!(
        !f.runtime
            .owner_fence()
            .expect("own current fence")
            .accepts_stamp(foreign_stamp)
    );
    let b = batch(&f, 1, vec![damage(f.targets[0], 0, 3)]);
    let staged = f
        .runtime
        .stage_spell_batch(&b)
        .expect("before actual handoff");
    f.runtime.retire_owner_cycle();
    assert!(f.runtime.owner_fence().is_err());
    assert!(f.runtime.issue_owner_work().is_err());
    assert!(f.runtime.commit_spell_batch(staged).is_err());
    // This is a structural receipt check only: every public owner read is now
    // denied by the retired independent continuity authority.
    assert!(matches!(
        &f.runtime.carrier.slots[1],
        Slot::CreatureOccupied { health: 20, .. }
    ));
    assert!(!f.runtime.owner_cycle.accepts_stamp(stamp));
}

#[test]
fn facing_is_unknown_until_real_cardinal_commit_and_failed_compare_does_not_turn_actor() {
    let mut f = fixture_with_position(1, true);
    let (_, original) = f
        .runtime
        .positioned_player_for_session(f.session)
        .expect("actual owner roster")
        .expect("pinned entry");
    assert_eq!(original.facing(), None);
    let p = original.position();
    let east = f
        .runtime
        .borrow_movement_position()
        .commit_cardinal(original, MovementLocalPosition { x: p.x + 1, ..p })
        .expect("real cardinal position owner");
    assert_eq!(east.facing(), Some(MovementFacing::East));
    assert!(
        f.runtime
            .borrow_movement_position()
            .commit_cardinal(original, MovementLocalPosition { y: p.y - 1, ..p })
            .is_err()
    );
    let (_, current) = f
        .runtime
        .positioned_player_for_session(f.session)
        .expect("current owner")
        .expect("current actor");
    assert_eq!(current, east);
    let north = f
        .runtime
        .borrow_movement_position()
        .commit_cardinal(
            current,
            MovementLocalPosition {
                y: current.position().y - 1,
                ..current.position()
            },
        )
        .expect("real northward write");
    assert_eq!(north.facing(), Some(MovementFacing::North));
}

#[test]
#[allow(dead_code)]
fn accepted_d140_layout_receipt_is_separate_from_the_local_spell_candidate_budget() {
    // Exact accepted HEAD representation, deliberately excluding new candidate
    // fields. This is a layout-only receipt, never another runtime HP carrier.
    struct AcceptedPosition {
        actor_local_id: ActorLocalId,
        actor_local_generation: ActorLocalGeneration,
        context: PreProductionPositionContext,
        position: LocalPosition,
        revision: u64,
    }
    enum AcceptedSlot {
        VacantReusable {
            generation: u64,
            next_free: Option<u32>,
        },
        Occupied {
            generation: u64,
            actor: ActorState,
            game_session_id: Option<GameSessionId>,
            committed: bool,
            position: Option<AcceptedPosition>,
            control_loss: Option<ControlLossMark>,
        },
        CreatureOccupied {
            generation: u64,
            actor: ActorState,
            position: Option<AcceptedPosition>,
            target_identity: Arc<[u8]>,
            health: i64,
            committed: Box<DamageReceipts>,
            damage_contributors: Box<DamageContributors>,
        },
        Exhausted {
            generation: u64,
        },
    }
    assert_eq!(
        std::mem::size_of::<AcceptedSlot>(),
        168,
        "accepted D140 representation"
    );
    assert_eq!(
        std::mem::size_of::<Slot>(),
        // D314's existing 184-byte budget includes the owner's derived translation
        // revision (176 + one u64); the accepted historical layout above is unchanged.
        184,
        "explicit local SPELL-BATCH candidate"
    );
    assert_eq!(
        std::mem::size_of::<Slot>() * 32,
        5888,
        "candidate 32-slot inline storage; heap state separately bounded"
    );
}

#[test]
fn source_metadata_touches_reserve_real_slots_without_synthesized_combat_effects() {
    use super::super::runtime_actor_companion::{
        CompiledCreaturePolicies, CompiledCreaturePolicy, CreatureFlags,
    };
    let mut f = fixture_with_position(1, true);
    let policy = CompiledCreaturePolicy {
        definition_key: "creature:rat".into(),
        definition_revision: "test:qualified:1".into(),
        display_name: "Rat".into(),
        maximum_health: 20,
        forge_difficulty: None,
        base_speed: 100,
        outfit_look_type: 21,
        object_look_type: None,
        summonable: true,
        convinceable: true,
        mana_cost: Some(200),
        is_familiar: false,
        condition_immunities: vec![],
        defense: Some(1),
        armor: Some(0),
        mitigation: None,
        resistances: vec![],
        damage_immunities: vec![],
        healing_from_damage: vec![],
        preferred_distance: Some(1),
        reward_boss: Some(false),
        blocked_by_nearby_players: false,
        flags: CreatureFlags {
            attackable: true,
            illusionable: true,
            health_hidden: false,
        },
    };
    f.runtime
        .install_companion_policies(
            CompiledCreaturePolicies::from_active_artifact([1; 32], vec![policy]).unwrap(),
        )
        .unwrap();
    f.runtime
        .install_creature_policy(f.targets[0], "creature:rat")
        .unwrap();
    let snapshot = f.runtime.companion_snapshot(f.targets[0]).unwrap();
    let mut original = batch(&f, 1, vec![]);
    original.anchor = Some(SpellAnchor {
        expected_revision: 1,
        next_revision: 2,
        paid_mana: 0,
        paid_soul: 0,
        cooldown_deadlines: vec![],
    });
    original.binding = b"{\"source\":\"qualified-familiar-metadata\"}".to_vec();
    let touches =
        QualifiedCompanionTouches::bind(&mut original, std::slice::from_ref(&snapshot)).unwrap();
    let mut staged = f
        .runtime
        .stage_spell_batch_with_companion_touches(&original, &touches)
        .unwrap();
    assert!(staged.player_effects().is_empty());
    f.runtime.reserve_spell_batch(&mut staged).unwrap();
    assert!(f.runtime.actor_spell_reserved(f.targets[0]));
    assert_eq!(
        f.runtime.mark_companion_party_protection(&snapshot),
        Err(oteryn_gameplay_domain::domain::carrier_values::CarrierError::PlanConflict)
    );
    assert_eq!(health(&f, 0), 20);
    // Retention and rebuilding preserve the exact actual slot reservation, with no zero hit.
    drop(staged);
    let mut staged = f
        .runtime
        .stage_spell_batch_with_companion_touches(&original, &touches)
        .unwrap();
    f.runtime.reserve_spell_batch(&mut staged).unwrap();
    f.runtime
        .release_companion_touches_for_source_commit(&mut staged)
        .unwrap();
    assert!(!f.runtime.actor_spell_reserved(f.targets[0]));
    assert!(f.runtime.actor_spell_reserved(f.caster));
    f.runtime
        .mark_companion_party_protection(&snapshot)
        .unwrap();
    // Source metadata is no longer in unchanged replacements and cannot be reverted by payment.
    f.runtime.validate_staged_spell_batch(&staged).unwrap();
    assert!(
        f.runtime
            .companion_snapshot(f.targets[0])
            .unwrap()
            .state
            .party_protection
    );
    assert_eq!(health(&f, 0), 20);
    let mut changed = original.clone();
    changed.binding = b"{\"source_companion_touches\":\"forged\"}".to_vec();
    assert!(matches!(
        f.runtime
            .stage_spell_batch_with_companion_touches(&changed, &touches),
        Err(Error::CommandConflict)
    ));
    // This test stops at physical source staging: it makes no assertion of durable receipt authority.
}

#[test]
fn source_relocation_stages_same_slot_with_batch_and_reserves_destination_until_original_commit() {
    // This sealed fixture covers physical owner atomicity only. Production eligibility is
    // constructed exclusively by the World/SQL relocation owner, never these coordinates.
    struct Proof(
        ExactActorRef,
        MovementPositionSnapshot,
        MovementLocalPosition,
    );
    impl relocation_seal::Sealed for Proof {}
    impl SpellRelocationProof for Proof {
        fn parts(
            &self,
        ) -> (
            ExactActorRef,
            MovementPositionSnapshot,
            MovementLocalPosition,
        ) {
            (self.0, self.1, self.2)
        }
    }
    let mut f = fixture_with_position(1, true);
    let expected = f.runtime.read_actor_position(f.caster).unwrap();
    assert_eq!(expected.last_translation_revision(), 0);
    let p = expected.position();
    let destination = MovementLocalPosition { x: p.x + 1, ..p };
    let mut original = batch(&f, 1, vec![damage(f.targets[0], 0, 3)]);
    original.binding = b"{\"source\":\"sealed-physical-relocation-test\"}".to_vec();
    let relocation =
        QualifiedSpellRelocation::bind(&mut original, Proof(f.caster, expected, destination))
            .unwrap();
    assert!(matches!(
        f.runtime.stage_spell_batch(&original),
        Err(Error::InvalidBatch)
    ));
    let mut staged = f
        .runtime
        .stage_spell_batch_with_relocation(&original, &relocation)
        .unwrap();
    f.runtime.reserve_spell_batch(&mut staged).unwrap();
    assert_eq!(f.runtime.read_actor_position(f.caster).unwrap(), expected);
    assert_eq!(health(&f, 0), 20);
    assert!(
        f.runtime
            .position_occupied_by_other(f.targets[2], destination)
            .unwrap()
    );
    assert!(
        f.runtime
            .current_cell_occupied_except(destination, f.targets[2])
    );
    // The issuer's own reservation is invisible to the other-actor census but not to its own.
    assert!(
        !f.runtime
            .position_occupied_by_other(f.caster, destination)
            .unwrap()
    );
    assert!(
        f.runtime
            .reserved_into_by_own_pending(f.caster, destination)
            .unwrap()
    );
    assert!(!f.runtime.reserved_into_by_own_pending(f.caster, p).unwrap());
    drop(staged);
    let staged = f
        .runtime
        .stage_spell_batch_with_relocation(&original, &relocation)
        .unwrap();
    assert!(f.runtime.commit_spell_batch(staged).unwrap().applied);
    let current = f.runtime.read_actor_position(f.caster).unwrap();
    assert_eq!(current.position(), destination);
    assert_eq!(current.revision(), expected.revision() + 1);
    assert_eq!(current.last_translation_revision(), current.revision());
    assert_eq!(current.facing(), expected.facing());
    assert_eq!(health(&f, 0), 17);
    let replay = f
        .runtime
        .stage_spell_batch_with_relocation(&original, &relocation)
        .unwrap();
    assert!(!f.runtime.commit_spell_batch(replay).unwrap().applied);
    assert_eq!(f.runtime.read_actor_position(f.caster).unwrap(), current);
}

fn master_assignment_fixture() -> Fixture {
    use super::super::runtime_actor_companion::{
        CompiledCreaturePolicies, CompiledCreaturePolicy, CreatureFlags,
    };
    let mut f = fixture_with_position(1, true);
    let policy = CompiledCreaturePolicy {
        definition_key: "creature:rat".into(),
        definition_revision: "test:qualified:1".into(),
        display_name: "Rat".into(),
        maximum_health: 20,
        forge_difficulty: None,
        base_speed: 100,
        outfit_look_type: 21,
        object_look_type: None,
        summonable: true,
        convinceable: true,
        mana_cost: Some(200),
        is_familiar: false,
        condition_immunities: vec![],
        defense: Some(1),
        armor: Some(0),
        mitigation: None,
        resistances: vec![],
        damage_immunities: vec![],
        healing_from_damage: vec![],
        preferred_distance: Some(1),
        blocked_by_nearby_players: false,
        reward_boss: Some(false),
        flags: CreatureFlags {
            attackable: true,
            illusionable: true,
            health_hidden: false,
        },
    };
    f.runtime
        .install_companion_policies(
            CompiledCreaturePolicies::from_active_artifact([1; 32], vec![policy]).unwrap(),
        )
        .unwrap();
    for actor in &f.targets {
        f.runtime
            .install_creature_policy(*actor, "creature:rat")
            .unwrap();
    }
    f
}

fn master_assignment_batch(f: &Fixture, sequence: u64) -> OwnerCombatBatch {
    let expected = f.runtime.companion_snapshot(f.targets[0]).unwrap();
    let assignment = f
        .runtime
        .prepare_companion_assignment(f.caster, f.session, &expected)
        .unwrap();
    batch(
        f,
        sequence,
        vec![OwnerCombatEffect {
            target: f.targets[0],
            sub_ordinal: 0,
            change: OwnerCombatChange::CompanionMaster(Box::new(assignment)),
        }],
    )
}

#[test]
fn actual_master_assignment_reserves_and_retries_without_early_install_or_second_assignment() {
    let mut f = master_assignment_fixture();
    let original = master_assignment_batch(&f, 1);
    let before = f.runtime.companion_snapshot(f.targets[0]).unwrap();
    let mut staged = f.runtime.stage_spell_batch(&original).unwrap();
    f.runtime.reserve_spell_batch(&mut staged).unwrap();
    assert_eq!(f.runtime.companion_snapshot(f.targets[0]).unwrap(), before);
    assert!(f.runtime.actor_spell_reserved(f.caster));
    assert!(f.runtime.actor_spell_reserved(f.targets[0]));
    assert_eq!(
        f.runtime
            .compare_assign_companion(f.caster, f.session, &before),
        Err(oteryn_gameplay_domain::domain::carrier_values::CarrierError::PlanConflict)
    );
    let competing = batch(&f, 2, vec![damage(f.targets[0], 0, 1)]);
    assert!(matches!(
        f.runtime.stage_spell_batch(&competing),
        Err(Error::SnapshotChanged)
    ));
    // A definite rollback frees the same genuine slots without changing their master.
    f.runtime
        .release_definitely_uncommitted_spell_batch(&staged)
        .unwrap();
    assert!(!f.runtime.actor_spell_reserved(f.caster));
    assert!(!f.runtime.actor_spell_reserved(f.targets[0]));
    assert_eq!(f.runtime.companion_snapshot(f.targets[0]).unwrap(), before);
    let mut retry = f.runtime.stage_spell_batch(&original).unwrap();
    f.runtime.reserve_spell_batch(&mut retry).unwrap();
    drop(retry);
    let retry = f.runtime.stage_spell_batch(&original).unwrap();
    assert!(f.runtime.commit_spell_batch(retry).unwrap().applied);
    let after = f.runtime.companion_snapshot(f.targets[0]).unwrap();
    assert_eq!(
        after.state.master,
        Some(super::super::runtime_actor_companion::CompanionMaster {
            actor: f.caster,
            session: f.session
        })
    );
    assert_eq!(
        (after.health, after.position, after.position_revision),
        (before.health, before.position, before.position_revision)
    );
    let replay = f.runtime.stage_spell_batch(&original).unwrap();
    assert!(!f.runtime.commit_spell_batch(replay).unwrap().applied);
    assert_eq!(f.runtime.companion_snapshot(f.targets[0]).unwrap(), after);
}

#[test]
fn master_assignment_refuses_substituted_target_session_and_stale_actual_predecessor() {
    let mut f = master_assignment_fixture();
    let original = master_assignment_batch(&f, 1);
    let mut substituted = original.clone();
    substituted.effects[0].target = f.targets[1];
    assert!(matches!(
        f.runtime.stage_spell_batch(&substituted),
        Err(Error::InvalidCondition)
    ));
    let mut foreign_session = original.clone();
    foreign_session.command = oteryn_gameplay_foundation::foundation::CommandRef::new(
        oteryn_gameplay_foundation::foundation::GameSessionId::decode(&uuid(0x25)).unwrap(),
        original.command.command_id(),
    );
    assert!(f.runtime.stage_spell_batch(&foreign_session).is_err());
    assert_eq!(
        f.runtime
            .companion_snapshot(f.targets[0])
            .unwrap()
            .state
            .master,
        None
    );
    let staged = f.runtime.stage_spell_batch(&original).unwrap();
    let before = f.runtime.companion_snapshot(f.targets[0]).unwrap();
    // Change only the genuine current master after staging, through its actual owner.
    f.runtime
        .compare_assign_companion(f.caster, f.session, &before)
        .unwrap();
    assert!(matches!(
        f.runtime.commit_spell_batch(staged),
        Err(Error::SnapshotChanged)
    ));
    assert!(f.runtime.stage_spell_batch(&original).is_err());
    assert_eq!(health(&f, 0), 20);
    assert_eq!(
        f.runtime
            .companion_snapshot(f.targets[1])
            .unwrap()
            .state
            .master,
        None
    );
}

#[test]
fn master_assignment_payment_requires_real_player_preflight_and_cannot_be_deferred() {
    use super::super::runtime_actor_spell_types::DeferredCommitAuthority;
    let mut f = master_assignment_fixture();
    let original = master_assignment_batch(&f, 1);
    let mut paid = original.clone();
    paid.anchor = Some(SpellAnchor {
        expected_revision: 1,
        next_revision: 2,
        paid_mana: 200,
        paid_soul: 0,
        cooldown_deadlines: vec![],
    });
    let staged = f.runtime.stage_spell_batch(&paid).unwrap();
    assert!(matches!(
        f.runtime.commit_spell_batch(staged),
        Err(Error::PlayerVitalsOwnerRequired)
    ));
    assert_eq!(
        f.runtime
            .companion_snapshot(f.targets[0])
            .unwrap()
            .state
            .master,
        None
    );
    let mut due = original.clone();
    let scope = oteryn_gameplay_foundation::foundation::RuntimeScopeRefV1::channel(
        f.runtime.binding().world_id(),
        f.runtime.binding().channel_id().expect("Channel fixture"),
    );
    let stamp = f.runtime.issue_owner_work().unwrap();
    due.deferred = Some(
        DeferredCommitAuthority::from_due(
            f.runtime.owner_fence().unwrap(),
            scope,
            f.runtime.binding().scope_generation(),
            stamp,
            1,
            1,
            original.binding.clone(),
            &due,
        )
        .unwrap(),
    );
    assert!(matches!(
        f.runtime.stage_spell_batch(&due),
        Err(Error::InvalidCondition)
    ));
    assert_eq!(
        f.runtime
            .companion_snapshot(f.targets[0])
            .unwrap()
            .state
            .master,
        None
    );
}

/// SPELL-LOCK-2 §1.3: a condition commit on a reserved slot refuses retryably and writes
/// nothing, so the reserving batch's whole-slot equality still holds at its install.
#[test]
fn condition_commit_on_a_reserved_slot_refuses_until_the_batch_ends() {
    use oteryn_simulation_determinism::{DecisionOccurrenceId, SemanticTimeMicros};
    let mut f = fixture(1);
    let plan = f
        .runtime
        .prepare_actor_condition_expiry(
            f.targets[0],
            None,
            DecisionOccurrenceId::from_bytes([3; 16]),
            SemanticTimeMicros::from_micros(0),
        )
        .expect("prepared before the reservation");
    let original = batch(&f, 1, vec![damage(f.targets[0], 0, 3)]);
    let mut staged = f.runtime.stage_spell_batch(&original).unwrap();
    f.runtime.reserve_spell_batch(&mut staged).unwrap();
    assert_eq!(
        f.runtime
            .commit_actor_condition(&plan, SemanticTimeMicros::from_micros(0)),
        Err(crate::carrier::ConditionOwnerError::Actor(
            oteryn_gameplay_domain::domain::carrier_values::CarrierError::PlanConflict
        ))
    );
    assert_eq!(f.runtime.validate_staged_spell_batch(&staged), Ok(()));
    f.runtime
        .commit_spell_batch(staged)
        .expect("the batch installs");
    assert_eq!(health(&f, 0), 17);
}

/// SPELL-LOCK-2 §1.3: a cure-only actor of a source creature heal-and-cure is checked like a
/// healed one, so a reserved slot refuses retryably and neither HP nor any condition moves.
#[test]
fn cure_only_actor_on_a_reserved_slot_refuses_heal_and_cure() {
    let mut f = fixture(1);
    let original = batch(&f, 1, vec![damage(f.targets[0], 0, 3)]);
    let mut staged = f.runtime.stage_spell_batch(&original).unwrap();
    f.runtime.reserve_spell_batch(&mut staged).unwrap();
    let before = f
        .runtime
        .actor_conditions(f.targets[0], None)
        .unwrap()
        .clone();
    let content = f.runtime.content_pin().server_artifact_digest();
    assert_eq!(
        f.runtime
            .commit_source_creature_heal_and_cure(content, &[], &[f.targets[0]], 100),
        Err(oteryn_gameplay_domain::domain::carrier_values::CarrierError::PlanConflict)
    );
    assert_eq!(
        f.runtime.actor_conditions(f.targets[0], None).unwrap(),
        &before
    );
    assert_eq!(f.runtime.validate_staged_spell_batch(&staged), Ok(()));
    f.runtime
        .commit_spell_batch(staged)
        .expect("the batch installs");
    assert_eq!(health(&f, 0), 17);
}

#[test]
fn original_microseconds_survive_retention_and_same_millisecond_substitution_refuses() {
    use oteryn_simulation_determinism::SemanticTimeMicros;
    let mut f = fixture(1);
    let mut original = batch(&f, 1, vec![damage(f.targets[0], 0, 3)]);
    original.now_us = Some(SemanticTimeMicros::from_micros(100_123));
    let staged = f.runtime.stage_spell_batch(&original).expect("stage");
    assert!(
        f.runtime
            .commit_spell_batch(staged)
            .expect("commit")
            .applied
    );
    let retained = f
        .runtime
        .retained_spell_batch(f.caster, original.attacker, 1, original.command)
        .expect("retained read")
        .expect("original");
    assert_eq!(retained.now_us, original.now_us);
    let mut changed = retained.clone();
    changed.now_us = Some(SemanticTimeMicros::from_micros(100_124));
    assert!(matches!(
        f.runtime.stage_spell_batch(&changed),
        Err(Error::CommandConflict)
    ));
    changed.now_us = None;
    assert!(matches!(
        f.runtime.stage_spell_batch(&changed),
        Err(Error::CommandConflict)
    ));
    let replay = f
        .runtime
        .stage_spell_batch(&retained)
        .expect("exact replay");
    assert!(
        !f.runtime
            .commit_spell_batch(replay)
            .expect("replay")
            .applied
    );
}

#[test]
fn inconsistent_microseconds_refuse_before_any_physical_write() {
    use oteryn_simulation_determinism::SemanticTimeMicros;
    let f = fixture(1);
    let mut original = batch(&f, 1, vec![damage(f.targets[0], 0, 3)]);
    original.now_us = Some(SemanticTimeMicros::from_micros(101_000));
    assert!(matches!(
        f.runtime.stage_spell_batch(&original),
        Err(Error::InvalidBatch)
    ));
    assert_eq!(health(&f, 0), 20);
}

#[test]
fn due_authority_binds_submillisecond_time_and_presence() {
    use super::super::runtime_actor_spell_types::DeferredCommitAuthority;
    use oteryn_simulation_determinism::SemanticTimeMicros;
    let mut f = fixture(1);
    let mut due = batch(&f, 1, vec![damage(f.targets[0], 0, 3)]);
    due.now_us = Some(SemanticTimeMicros::from_micros(100_123));
    let stamp = f.runtime.issue_owner_work().expect("owner work");
    let binding = f.runtime.binding();
    let scope = oteryn_gameplay_foundation::foundation::RuntimeScopeRefV1::channel(
        binding.world_id(),
        binding.channel_id().expect("Channel fixture"),
    );
    let token = DeferredCommitAuthority::from_due(
        f.runtime.owner_fence().expect("current fence"),
        scope,
        binding.scope_generation(),
        stamp,
        1,
        1,
        due.binding.clone(),
        &due,
    )
    .expect("due provenance");
    assert!(token.matches(&due, scope, binding.scope_generation()));
    let mut changed = due.clone();
    changed.now_us = Some(SemanticTimeMicros::from_micros(100_124));
    assert!(!token.matches(&changed, scope, binding.scope_generation()));
    changed.now_us = None;
    assert!(!token.matches(&changed, scope, binding.scope_generation()));
}

#[test]
fn target_move_turn_is_in_place_and_stale_snapshot_cannot_turn() {
    let mut f = fixture_with_position(1, true);
    let (_, original) = f
        .runtime
        .positioned_player_for_session(f.session)
        .expect("owner roster")
        .expect("pinned entry");
    let current = f
        .runtime
        .borrow_movement_position()
        .commit_turn(original, MovementFacing::West)
        .expect("owner turn");
    assert_eq!(current.position(), original.position());
    assert_eq!(current.revision(), original.revision() + 1);
    assert_eq!(current.facing(), Some(MovementFacing::West));
    assert!(
        f.runtime
            .borrow_movement_position()
            .commit_turn(original, MovementFacing::North)
            .is_err()
    );
    let (_, after) = f
        .runtime
        .positioned_player_for_session(f.session)
        .expect("roster")
        .expect("entry");
    assert_eq!(after, current);
}

fn instance_spell_fixture(local: u8, generation: u64) -> Result<Fixture, String> {
    use oteryn_gameplay_foundation::foundation::{NodeId, WorldId};
    let world = WorldId::decode(&uuid(0x40)).map_err(|error| format!("{error:?}"))?;
    let scope =
        RuntimeScopeRefV1::instance(world, uuid(local)).map_err(|error| format!("{error:?}"))?;
    let mut runtime = ChannelRuntimeV1::from_committed_scope_assignment(
        scope,
        NodeId::decode(&uuid(0x42)).map_err(|error| format!("{error:?}"))?,
        1,
        generation,
        1,
        "runtime-scope-assignment:1",
        4,
        oteryn_gameplay_content::content::channel_content_pin::ChannelContentPin::test(world),
    )
    .map_err(|error| format!("{error:?}"))?;
    let session = GameSessionId::decode(&uuid(0x21)).map_err(|error| format!("{error:?}"))?;
    let reservation = runtime
        .reserve_fresh_session(session)
        .map_err(|error| format!("{error:?}"))?;
    let caster = runtime
        .commit_fresh_session(reservation)
        .map_err(|error| format!("{error:?}"))?;
    runtime
        .initialize_movement_test_position(caster, position(10))
        .map_err(|error| format!("{error:?}"))?;
    let targets = (11..14)
        .map(|x| runtime.admit_test_creature(position(x)))
        .collect::<Result<Vec<_>, _>>()
        .map_err(|error| format!("{error:?}"))?;
    Ok(Fixture {
        runtime,
        caster,
        targets,
        session,
    })
}

#[test]
fn channel_candidate_v1_bytes_remain_pinned() -> Result<(), String> {
    let f = fixture(1);
    let candidate = batch(&f, 1, vec![damage(f.targets[0], 0, 3)]);
    let encoded = canonical_binding(&candidate).map_err(|error| format!("{error:?}"))?;
    // Golden from the accepted Channel candidate-v1 representation: one caster,
    // one damage target, no anchor or deferred phase. Instance support must not
    // invalidate a retained Channel reservation or change its replay identity.
    assert_eq!(encoded.len(), 429);
    let digest: [u8; 32] = Sha256::digest(&encoded).into();
    assert_eq!(
        digest,
        [
            0x9a, 0x74, 0x8f, 0xb1, 0x09, 0x94, 0x00, 0x64, 0xc4, 0xee, 0x68, 0x1c, 0x19, 0xd7,
            0xa9, 0x59, 0xff, 0x84, 0x13, 0xf0, 0x80, 0x0e, 0xf7, 0x16, 0x2a, 0x86, 0x58, 0x60,
            0x37, 0xe0, 0x64, 0x08,
        ]
    );
    Ok(())
}

#[test]
fn instance_spell_batch_commits_and_replays_without_channel_alias() -> Result<(), String> {
    let mut instance = instance_spell_fixture(0x41, 1)?;
    let channel = fixture(1);
    let candidate = batch(&instance, 1, vec![damage(instance.targets[0], 0, 3)]);
    let channel_candidate = batch(&channel, 1, vec![damage(channel.targets[0], 0, 3)]);
    // The local UUID, world and slot generations deliberately match. Only the
    // actual namespace differs, and it remains part of the canonical identity.
    assert_eq!(instance.caster.world_id(), channel.caster.world_id());
    assert_eq!(
        instance.caster.0.actor_local_id,
        channel.caster.0.actor_local_id
    );
    assert_eq!(
        instance.caster.0.actor_local_generation,
        channel.caster.0.actor_local_generation
    );
    assert_ne!(
        canonical_binding(&candidate).map_err(|error| format!("{error:?}"))?,
        canonical_binding(&channel_candidate).map_err(|error| format!("{error:?}"))?,
    );
    let mut staged = instance
        .runtime
        .stage_spell_batch(&candidate)
        .map_err(|error| format!("{error:?}"))?;
    assert_eq!(health(&instance, 0), 20);
    instance
        .runtime
        .reserve_spell_batch(&mut staged)
        .map_err(|error| format!("{error:?}"))?;
    assert!(instance.runtime.actor_spell_reserved(instance.caster));
    assert!(instance.runtime.actor_spell_reserved(instance.targets[0]));
    let receipt = instance
        .runtime
        .commit_spell_batch(staged)
        .map_err(|error| format!("{error:?}"))?;
    assert!(receipt.applied);
    assert!(!instance.runtime.actor_spell_reserved(instance.caster));
    assert!(!instance.runtime.actor_spell_reserved(instance.targets[0]));
    assert_eq!(health(&instance, 0), 17);
    let staged = instance
        .runtime
        .stage_spell_batch(&candidate)
        .map_err(|error| format!("{error:?}"))?;
    let replay = instance
        .runtime
        .commit_spell_batch(staged)
        .map_err(|error| format!("{error:?}"))?;
    assert!(!replay.applied);
    assert_eq!(health(&instance, 0), 17);
    let changed = batch(&instance, 1, vec![damage(instance.targets[0], 0, 4)]);
    assert!(matches!(
        instance.runtime.stage_spell_batch(&changed),
        Err(Error::CommandConflict)
    ));
    assert_eq!(health(&instance, 0), 17);

    let foreign = instance_spell_fixture(0x51, 1)?;
    let newer = instance_spell_fixture(0x41, 2)?;
    for runtime in [&channel.runtime, &foreign.runtime, &newer.runtime] {
        assert!(matches!(
            runtime.stage_spell_batch(&candidate),
            Err(Error::Owner(CarrierError::WrongScope))
        ));
    }
    for target in [channel.targets[0], foreign.targets[0]] {
        let mixed = batch(&instance, 2, vec![damage(target, 0, 3)]);
        assert!(matches!(
            canonical_binding(&mixed),
            Err(Error::Owner(CarrierError::WrongScope))
        ));
        assert!(matches!(
            instance.runtime.stage_spell_batch(&mixed),
            Err(Error::Owner(CarrierError::WrongScope))
        ));
    }
    assert_eq!(health(&channel, 0), 20);
    assert_eq!(health(&foreign, 0), 20);
    assert_eq!(health(&newer, 0), 20);
    assert_eq!(health(&instance, 0), 17);
    Ok(())
}

#[test]
fn charm_children_keep_exact_deferred_phase_replay_and_damage_preimage() {
    use super::super::runtime_actor_spell_types::DeferredCommitAuthority;
    let mut f = fixture_with_position(1, true);
    use super::super::runtime_actor_companion::{
        CompiledCreaturePolicies, CompiledCreaturePolicy, CreatureFlags,
    };
    let policy = CompiledCreaturePolicy {
        definition_key: "test:creature".into(),
        definition_revision: "test:qualified:1".into(),
        display_name: "Rat".into(),
        maximum_health: 20,
        forge_difficulty: None,
        base_speed: 100,
        outfit_look_type: 21,
        object_look_type: None,
        summonable: true,
        convinceable: true,
        mana_cost: Some(200),
        is_familiar: false,
        condition_immunities: vec![],
        defense: Some(1),
        armor: Some(0),
        mitigation: None,
        resistances: vec![],
        damage_immunities: vec![],
        healing_from_damage: vec![],
        preferred_distance: Some(1),
        reward_boss: Some(false),
        blocked_by_nearby_players: false,
        flags: CreatureFlags {
            attackable: true,
            illusionable: true,
            health_hidden: false,
        },
    };
    f.runtime
        .install_companion_policies(
            CompiledCreaturePolicies::from_active_artifact([1; 32], vec![policy]).unwrap(),
        )
        .unwrap();
    f.runtime
        .install_creature_policy(f.targets[0], "test:creature")
        .unwrap();
    let mut original = batch(&f, 1, vec![damage(f.targets[0], 0, 2)]);
    original.binding = br#"{"source":"original"}"#.to_vec();
    let source_binding = original.binding.clone();
    let direct = QualifiedSpellChildren::bind(
        &f.runtime,
        &mut original,
        vec![SpellCharmChild::Damage(damage(
            f.targets[0],
            MAX_EFFECTS as u16,
            3,
        ))],
    )
    .unwrap();
    let staged = f
        .runtime
        .stage_spell_batch_with_children(&original, &direct)
        .unwrap();
    assert!(f.runtime.commit_spell_batch(staged).unwrap().applied);
    assert_eq!(health(&f, 0), 15);
    for (phase, sequence, expected_health) in [(3, 1, 10), (4, 2, 5)] {
        let mut due = original.clone();
        due.binding = format!(r#"{{"source":"due-{phase}"}}"#).into_bytes();
        due.now_ms = 200 + u64::from(phase);
        due.effects = vec![damage(f.targets[0], phase, 2)];
        let stamp = f.runtime.issue_owner_work().unwrap();
        let binding = f.runtime.binding();
        due.deferred = Some(
            DeferredCommitAuthority::from_due(
                f.runtime.owner_fence().unwrap(),
                binding.runtime_scope(),
                binding.scope_generation(),
                stamp,
                phase,
                sequence,
                source_binding.clone(),
                &due,
            )
            .unwrap(),
        );
        let sealed = due.clone();
        let proof = QualifiedSpellChildren::bind(
            &f.runtime,
            &mut due,
            vec![SpellCharmChild::Damage(damage(
                f.targets[0],
                MAX_EFFECTS as u16,
                3,
            ))],
        )
        .unwrap();
        assert_eq!(
            due, sealed,
            "children never rewrite the scheduler's exact source token"
        );
        assert!(f.runtime.qualified_deferred_batch(&due));
        let mut changed = due.clone();
        changed.now_ms += 1;
        assert!(
            f.runtime
                .stage_spell_batch_with_children(&changed, &proof)
                .is_err()
        );
        let mut caller_phase = due.clone();
        caller_phase.deferred = None;
        assert!(
            f.runtime
                .stage_spell_batch_with_children(&caller_phase, &proof)
                .is_err()
        );
        let before = health(&f, 0);
        f.runtime
            .set_test_creature_health(f.targets[0], before - 1)
            .unwrap();
        assert!(matches!(
            f.runtime.stage_spell_batch_with_children(&due, &proof),
            Err(Error::SnapshotChanged)
        ));
        f.runtime
            .set_test_creature_health(f.targets[0], before)
            .unwrap();
        let staged = f
            .runtime
            .stage_spell_batch_with_children(&due, &proof)
            .unwrap();
        let receipt = f.runtime.commit_spell_batch(staged).unwrap();
        assert!(receipt.applied);
        assert_eq!(receipt.effects.len(), 2);
        assert_eq!(health(&f, 0), expected_health);
        let replay = f
            .runtime
            .stage_spell_batch_with_children(&due, &proof)
            .unwrap();
        assert!(!replay.will_apply());
        assert_eq!(replay.preview_effect_receipts(), receipt.effects.as_slice());
        assert!(!f.runtime.commit_spell_batch(replay).unwrap().applied);
        assert_eq!(health(&f, 0), expected_health);
        let mut substituted = due.clone();
        let other = QualifiedSpellChildren::bind(
            &f.runtime,
            &mut substituted,
            vec![SpellCharmChild::Damage(damage(
                f.targets[0],
                MAX_EFFECTS as u16,
                4,
            ))],
        )
        .unwrap();
        assert!(matches!(
            f.runtime
                .stage_spell_batch_with_children(&substituted, &other),
            Err(Error::CommandConflict)
        ));
    }
    let replay = f
        .runtime
        .stage_spell_batch_with_children(&original, &direct)
        .unwrap();
    assert!(
        !replay.will_apply(),
        "later phases never overwrite the caller-phase receipt"
    );
    assert!(!f.runtime.commit_spell_batch(replay).unwrap().applied);
    assert_eq!(health(&f, 0), 5);
}

#[test]
fn discovery_speed_refuses_reserved_slot_and_keeps_original_batch_committable() {
    let mut f = fixture(1);
    f.runtime
        .set_player_discovery_speed(f.caster, f.session, 12)
        .unwrap();
    let original = batch(&f, 1, vec![damage(f.targets[0], 0, 3)]);
    let mut staged = f.runtime.stage_spell_batch(&original).unwrap();
    f.runtime.reserve_spell_batch(&mut staged).unwrap();
    assert!(
        f.runtime
            .set_player_discovery_speed(f.caster, f.session, 0)
            .is_err()
    );
    assert_eq!(
        f.runtime
            .actor_active_speed_delta(
                f.caster,
                Some(f.session),
                oteryn_simulation_determinism::SemanticTimeMicros::from_micros(0)
            )
            .unwrap(),
        12
    );
    assert!(f.runtime.commit_spell_batch(staged).unwrap().applied);
    assert!(!f.runtime.actor_spell_reserved(f.caster));
}

#[test]
fn reused_creature_slot_rejects_old_generation_in_current_fact_readers() {
    let mut f = fixture(1);
    let old = f.targets[0];
    f.runtime
        .carrier
        .remove(&f.runtime.continuity, old.0)
        .unwrap();
    let replacement = f.runtime.admit_test_creature(position(15)).unwrap();
    assert_eq!(old.actor_local_id(), replacement.actor_local_id());
    assert_ne!(
        old.actor_local_generation(),
        replacement.actor_local_generation()
    );
    assert!(f.runtime.creature_combat_facts(old, 0).is_err());
    assert!(f.runtime.creature_spell_target_atom(old).is_err());
    assert!(f.runtime.actor_staff_visibility(old).is_err());
    assert!(
        f.runtime
            .position_occupied_by_other(old, position(12))
            .is_err()
    );
    assert!(
        f.runtime
            .reserved_into_by_own_pending(old, position(20))
            .is_err()
    );
    assert!(f.runtime.current_cell_occupied_except(position(20), old));
    assert_eq!(
        f.runtime
            .creature_combat_facts(replacement, 0)
            .unwrap()
            .health,
        20
    );
}

#[test]
fn raw_damage_batch_lethal_projection_retains_owner_timestamp() {
    let mut f = fixture(1);
    f.runtime
        .borrow_exact_actor_commit_at(456)
        .commit_raw_creature_damage_batch(
            &f.targets[..2],
            OwnerDamageCommand {
                target: b"test:creature",
                occurrence: b"test.raw.lethal",
                binding: b"test.raw.lethal\0binding",
                damage: 30,
            },
            |_| Ok(()),
        )
        .unwrap();
    let mut view = f.runtime.borrow_combat_death();
    for target in &f.targets[..2] {
        let lethal = view.committed_lethal_receipt(*target).unwrap();
        view.project_committed_lethal(lethal).unwrap();
        assert_eq!(view.projected_death_at_ms(*target).unwrap(), Some(456));
    }
}

#[test]
fn raw_hits_of_the_world_never_fill_the_receipts_of_a_creature() {
    let mut f = fixture(1);
    let target = f.targets[0];
    let health = f.runtime.creature_combat_facts(target, 0).unwrap().health;
    let hits = i64::try_from(COMBAT01_DAMAGE_RECEIPTS_PER_CREATURE_GENERATION_MAX).unwrap() + 2;
    assert!(health > hits);
    for hit in 1..=hits {
        let occurrence = format!("test.raw.{hit}");
        let binding = format!("{occurrence}\0binding");
        let result = f
            .runtime
            .borrow_exact_actor_commit_at(456)
            .commit_raw_creature_damage_batch(
                &[target],
                OwnerDamageCommand {
                    target: b"test:creature",
                    occurrence: occurrence.as_bytes(),
                    binding: binding.as_bytes(),
                    damage: 1,
                },
                |results| Ok(results[0]),
            )
            .unwrap();
        assert!(result.applied);
        assert_eq!(result.health_after, health - hit);
    }
}

#[test]
fn sapling_pressure_tick_binding_is_admitted_by_the_damage_ledger() {
    for due in [0, 256, u64::MAX] {
        let mut f = fixture(1);
        let (occurrence, binding) = super::super::activity_boss_spawn::sapling_pressure(due);
        f.runtime
            .borrow_exact_actor_commit_at(456)
            .commit_raw_creature_damage_batch(
                &f.targets[..1],
                OwnerDamageCommand {
                    target: b"test:creature",
                    occurrence: &occurrence,
                    binding: &binding,
                    damage: 1,
                },
                |_| Ok(()),
            )
            .unwrap();
    }
}

#[test]
fn pending_relocation_blocks_companion_and_saved_position_admission() {
    struct Proof(
        ExactActorRef,
        MovementPositionSnapshot,
        MovementLocalPosition,
    );
    impl relocation_seal::Sealed for Proof {}
    impl SpellRelocationProof for Proof {
        fn parts(
            &self,
        ) -> (
            ExactActorRef,
            MovementPositionSnapshot,
            MovementLocalPosition,
        ) {
            (self.0, self.1, self.2)
        }
    }
    let mut f = fixture_with_position(1, true);
    f.runtime
        .carrier
        .remove(&f.runtime.continuity, f.targets[2].0)
        .unwrap();
    let session = GameSessionId::decode(&uuid(0x23)).unwrap();
    let reserved = f.runtime.reserve_fresh_session(session).unwrap();
    let observer = f.runtime.commit_fresh_session(reserved).unwrap();
    f.runtime.initialize_first_entry_position(observer).unwrap();
    let expected = f.runtime.read_actor_position(f.caster).unwrap();
    let p = expected.position();
    let destination = MovementLocalPosition { x: p.x + 1, ..p };
    let empty = MovementLocalPosition { x: p.x + 2, ..p };
    let mut original = batch(&f, 1, vec![damage(f.targets[0], 0, 1)]);
    original.binding = br#"{"source":"reserved-destination-admission-test"}"#.to_vec();
    let relocation =
        QualifiedSpellRelocation::bind(&mut original, Proof(f.caster, expected, destination))
            .unwrap();
    let mut staged = f
        .runtime
        .stage_spell_batch_with_relocation(&original, &relocation)
        .unwrap();
    f.runtime.reserve_spell_batch(&mut staged).unwrap();
    f.runtime
        .carrier
        .remove(&f.runtime.continuity, f.targets[1].0)
        .unwrap();
    assert!(f.runtime.companion_creation_available(empty).unwrap());
    assert!(!f.runtime.companion_creation_available(destination).unwrap());
    let placed = f
        .runtime
        .place_admitted_respawn(observer, session, Some(destination), |_| true)
        .unwrap();
    assert_ne!(placed.position(), destination);
    f.runtime
        .place_respawned_player(observer, session, destination)
        .unwrap();
    assert!(!f.runtime.is_sole_current_actor_on_cell(observer).unwrap());
    f.runtime
        .release_definitely_uncommitted_spell_batch(&staged)
        .unwrap();
    f.runtime
        .place_respawned_player(observer, session, empty)
        .unwrap();
    assert!(f.runtime.companion_creation_available(destination).unwrap());
}
