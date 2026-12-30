use super::fixture::{Harness, debug, run};
use super::srx3_activity_source_fixture::{SourceScene, install_scene, prepare_player};
use super::{TestResult, reset};
use crate::content::bosses::activity_template::{PinnedActivitySourceRoom, captured_boss_levers};
use crate::durability::DurabilityError;
use crate::durability::quest_state::soul_war::SoulWarCommand;
use crate::durability::runtime_scope_assignment::{
    AssignmentCommand, AssignmentError, AssignmentOutcome, AssignmentRequest, AssignmentState,
    ControlActor, OperationKey, RegistrationError, RuntimeScopeAssignmentWriter,
};
use crate::foundation::{CommandStatus, MovementLocalPosition, RuntimeScopeRefV1};
use crate::gameplay_transport::COMMAND_HOLDER_WINDOW;
use crate::gameplay_transport::activity_content::{
    ASSIGNMENT_READ_FAILURES, ASSIGNMENT_READ_PAUSE, AssignmentReadFault,
};
use crate::gameplay_transport::capabilities::{
    BUNDLE_WORLD_OFFERED_CAPABILITIES, SelectedCapabilities,
};
use oteryn_gameplay_quests::quest::soul_war::MINIMUM_LEVEL;
use oteryn_protocol_oteryn::boss_encounter::{
    self as wire, BossActivityRefusal, BossActivityReply,
};
use std::{cell::Cell, sync::Arc};

#[test]
fn activity_assignment_retry_enters_after_one_unavailable_read_postgres() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    boss_lever(Fault::Read(AssignmentReadFault::UnavailableOnce))
}

/// The room content is already written when the registration reads run, so a busy database there
/// must be asked again: a final refusal would shut the player out of the boss.
#[test]
fn activity_assignment_retry_enters_after_one_busy_registration_read_postgres() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    boss_lever(Fault::Read(
        AssignmentReadFault::RegistrationUnavailableOnce,
    ))
}

#[test]
fn activity_assignment_retry_recovers_from_busy_activation_revalidation_postgres() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    boss_lever(Fault::Read(
        AssignmentReadFault::UnavailableOnceThenActivation,
    ))
}

#[test]
fn activity_assignment_retry_refuses_persistent_unavailability_without_writes_postgres()
-> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    boss_lever(Fault::Read(AssignmentReadFault::Unavailable))
}

#[test]
fn activity_assignment_retry_rejects_invalid_stored_state_without_retry_postgres() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    boss_lever(Fault::Read(AssignmentReadFault::InvalidStoredState))
}

#[test]
fn activity_assignment_retry_releases_transition_during_backoff_postgres() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    boss_lever(Fault::Backoff)
}

#[test]
fn activity_assignment_retry_bounds_transition_lock_after_backoff_postgres() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    boss_lever(Fault::TransitionDeadline)
}

#[test]
fn activity_assignment_retry_rejects_revocation_before_registration_postgres() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    boss_lever(Fault::RevokeAssignment)
}

#[test]
fn activity_assignment_retry_rejects_node_revocation_before_registration_postgres() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    boss_lever(Fault::RevokeNode)
}

#[test]
fn activity_assignment_retry_rejects_invalid_registration_reread_postgres() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    boss_lever(Fault::CorruptAssignmentHistory)
}

#[test]
fn activity_assignment_retry_refuses_superseded_activation_after_backoff_postgres() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    boss_lever(Fault::SupersedeActivation)
}

#[test]
fn activity_assignment_retry_bounds_source_lock_after_backoff_postgres() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    boss_lever(Fault::SourceDeadline)
}

#[test]
fn activity_assignment_retry_selects_replacement_allocation_postgres() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    boss_lever(Fault::ReplaceAllocation)
}

#[derive(Clone, Copy)]
enum Fault {
    Read(AssignmentReadFault),
    Backoff,
    TransitionDeadline,
    SourceDeadline,
    SupersedeActivation,
    ReplaceAllocation,
    RevokeAssignment,
    RevokeNode,
    CorruptAssignmentHistory,
}

fn boss_lever(scenario: Fault) -> TestResult {
    let fault = match scenario {
        Fault::Read(fault) => Some(fault),
        Fault::Backoff
        | Fault::TransitionDeadline
        | Fault::SourceDeadline
        | Fault::SupersedeActivation
        | Fault::ReplaceAllocation => Some(AssignmentReadFault::UnavailableOnce),
        _ => None,
    };
    super::kill_reward_e2e_fixtures::scenario_thread::run("activity-assignment-retry", move || {
        run(async move |admin| {
            reset();
            let creature = "oteryn:creature.goshnar_s_spite";
            let source = PinnedActivitySourceRoom::GoshnarsSpite;
            let candidate = captured_boss_levers()
                .map_err(debug)?
                .into_iter()
                .find(|row| row.creature_key.as_deref() == Some(creature))
                .ok_or("Spite lever capture")?;
            let &[x, y, z] = candidate.lever_positions.first().ok_or("Spite lever pad")?;
            let boss = candidate.boss_key().ok_or("Spite boss key")?;
            let scene = SourceScene::new(
                source,
                MovementLocalPosition {
                    x,
                    y,
                    floor: i16::try_from(z)?,
                },
            )?;
            let deps = scene.dependencies()?;
            let h = Harness::create_with_admission_seed(
                admin,
                "activity_assignment_retry",
                false,
                false,
            )
            .await?;
            let evidence = super::house_transfer_fixtures::RecoverySource::start(&h).await?;
            super::house_transfer_fixtures::prepare_owned_session(&h).await?;
            let seal = h.recovery.seal_current().map_err(debug)?;
            let authority = h
                .root
                .open_character_authority(&seal)
                .await
                .map_err(debug)?;
            let mut owner = deps.owner(&h, &authority);
            owner.evidence = &evidence.evidence;
            install_scene(&mut owner, &scene, source)?;
            super::boss_activity_fixtures::issue_content_and_reset(&h, &scene.pin).await?;
            let mut admitted = deps.admitted;
            admitted.continuity.selected_capabilities = SelectedCapabilities::select(
                BUNDLE_WORLD_OFFERED_CAPABILITIES,
                &[
                    4,
                    6,
                    7,
                    10,
                    11,
                    15,
                    18,
                    23,
                    92,
                    wire::CAPABILITY_BOSS_ENCOUNTER_V1,
                ],
            )
            .ok_or("native boss capabilities")?;
            prepare_player(&h, &owner, &mut admitted, MINIMUM_LEVEL).await?;
            let grant = super::soul_war_fixtures::command(
                &owner,
                admitted.game_session_id,
                1,
                SoulWarCommand::Start,
            )
            .await?;
            assert_eq!(grant.result, Ok(()));
            let origin = super::soul_war_fixtures::current(&owner, admitted.game_session_id)
                .await?
                .item_fence();
            admitted.item_fence = Some(origin);
            owner
                .activity_runtimes
                .remember(admitted)
                .map_err(|_| "current boss lever connection")?;
            let destination =
                super::activity_runtime_fixtures::allocate_ready_instance(&h, 218).await?;
            // Publish content as fixture setup, before checking the refused entry for writes.
            owner
                .prepare_soul_war_catalogue(admitted, &boss)
                .await
                .map_err(|_| "publish Spite catalogue")?;

            let mut expected_destination = destination;
            let payload = wire::encode_boss_key(creature).map_err(debug)?;
            let (reply, failures) = tokio::time::timeout(COMMAND_HOLDER_WINDOW * 5, async {
                let command = owner.boss_activity_wire(
                    admitted,
                    admitted.continuity.next_command_id,
                    wire::COMMAND_TYPE_BOSS_LEVER,
                    &payload,
                );
                let Some(fault) = fault else {
                    let pause = Arc::new(tokio::sync::Barrier::new(2));
                    let revoke = async {
                        pause.wait().await;
                        let result = change_registration_authority(&h, destination, scenario).await;
                        pause.wait().await;
                        result
                    };
                    let (reply, revoked) = tokio::join!(
                        ASSIGNMENT_READ_PAUSE.scope(Arc::clone(&pause), command),
                        revoke
                    );
                    revoked?;
                    return Ok::<_, Box<dyn std::error::Error>>((reply, 0));
                };
                ASSIGNMENT_READ_FAILURES.scope((fault, Cell::new(0)), async {
                    tokio::pin!(command);
                    if matches!(
                        scenario,
                        Fault::Backoff | Fault::TransitionDeadline | Fault::SourceDeadline
                            | Fault::SupersedeActivation | Fault::ReplaceAllocation
                    ) {
                        use std::{future::Future, task::Poll};

                        std::future::poll_fn(|cx| match command.as_mut().poll(cx) {
                            Poll::Ready(_) => Poll::Ready(Err("boss lever completed before backoff")),
                            Poll::Pending
                                if ASSIGNMENT_READ_FAILURES.with(|(_, failures)| failures.get() > 0) =>
                            {
                                Poll::Ready(Ok(()))
                            }
                            Poll::Pending => Poll::Pending,
                        })
                        .await?;
                        let transition = owner
                            .activity_runtimes
                            .transitions
                            .try_lock()
                            .map_err(|_| "another room must be able to take the transition lock during backoff")?;
                        match scenario {
                            Fault::TransitionDeadline => {
                                let reply = tokio::time::timeout(
                                    COMMAND_HOLDER_WINDOW * 2,
                                    command.as_mut(),
                                )
                                .await
                                .map_err(|_| "boss lever outlived the retry budget while waiting for the transition lock")?;
                                drop(transition);
                                return Ok((reply, ASSIGNMENT_READ_FAILURES.with(|(_, failures)| failures.get())));
                            }
                            Fault::SourceDeadline => {
                                let runtime = owner.runtime.lock().await;
                                drop(transition);
                                let reply = tokio::time::timeout(
                                    COMMAND_HOLDER_WINDOW * 2,
                                    command.as_mut(),
                                )
                                .await
                                .map_err(|_| "boss lever outlived the retry budget while waiting for the source runtime lock")?;
                                drop(runtime);
                                return Ok((reply, ASSIGNMENT_READ_FAILURES.with(|(_, failures)| failures.get())));
                            }
                            Fault::SupersedeActivation => {
                                supersede_activation(&h, origin.runtime_scope).await?;
                            }
                            Fault::ReplaceAllocation => {
                                revoke_assignment(&h, destination).await?;
                                expected_destination = super::activity_runtime_fixtures::allocate_ready_instance(&h, 217)
                                    .await?;
                            }
                            _ => {}
                        }
                        drop(transition);
                    }
                    Ok::<_, Box<dyn std::error::Error>>((
                        command.await,
                        ASSIGNMENT_READ_FAILURES.with(|(_, failures)| failures.get()),
                    ))
                })
                .await
            })
            .await
            .map_err(|_| "boss lever exceeded its assignment retry deadline")??;
            assert!(
                fault.is_none() || failures > 0,
                "the boss lever must reach the injected assignment read"
            );
            let (status, bytes) = reply.ok_or("boss lever command result")?;
            let reply = wire::decode_boss_activity_reply(&bytes).map_err(debug)?;
            if matches!(
                scenario,
                Fault::TransitionDeadline | Fault::SourceDeadline | Fault::SupersedeActivation
            ) || !matches!(
                fault,
                Some(
                    AssignmentReadFault::UnavailableOnce
                        | AssignmentReadFault::UnavailableOnceThenActivation
                        | AssignmentReadFault::RegistrationUnavailableOnce
                )
            ) {
                let expected = match (scenario, fault) {
                    (Fault::SupersedeActivation, _) => BossActivityRefusal::ContentChanged,
                    (_, None | Some(AssignmentReadFault::InvalidStoredState)) => {
                        BossActivityRefusal::AuthorityRejected
                    }
                    _ => BossActivityRefusal::ContentUnavailable,
                };
                assert_eq!(reply, BossActivityReply::Refused(expected));
                assert_eq!(status, CommandStatus::Rejected);
                if fault == Some(AssignmentReadFault::Unavailable) {
                    assert!(
                        failures > 1,
                        "persistent unavailability must exhaust retries"
                    );
                } else if fault.is_some() {
                    assert_eq!(failures, 1, "integrity failures are terminal");
                }
                assert!(owner.activity_runtimes.get(destination, 1).is_none());
                assert_eq!(
                    super::soul_war_fixtures::current(&owner, admitted.game_session_id)
                        .await?
                        .item_fence(),
                    origin,
                );
                let entry_exists: bool = sqlx::query_scalar(
                    "SELECT EXISTS (SELECT 1 FROM game_activity_handoff_groups)
                        OR EXISTS (SELECT 1 FROM game_activity_runtime_entries)
                        OR EXISTS (SELECT 1 FROM game_activity_handoff_participants)
                        OR EXISTS (SELECT 1 FROM game_activity_runtime_placements)
                        OR EXISTS (SELECT 1 FROM game_boss_room_activities)
                        OR EXISTS (SELECT 1 FROM game_boss_room_participants)",
                )
                .fetch_one(&h.pool)
                .await?;
                assert!(
                    !entry_exists,
                    "the refusal must leave no durable boss entry"
                );
            } else {
                let BossActivityReply::Accepted { handoff, .. } = reply else {
                    return Err(format!("expected accepted boss entry, got {reply:?}").into());
                };
                assert_eq!(status, CommandStatus::Accepted);
                let expected_failures =
                    if fault == Some(AssignmentReadFault::UnavailableOnceThenActivation) {
                        2
                    } else {
                        1
                    };
                assert_eq!(failures, expected_failures);
                let RuntimeScopeRefV1::Instance { instance_id, .. } = expected_destination else {
                    return Err("allocated boss destination must be an instance".into());
                };
                let committed: bool = sqlx::query_scalar(
                    "SELECT EXISTS (SELECT 1 FROM game_activity_handoff_groups
                        JOIN game_activity_runtime_entries USING (handoff_id)
                        WHERE handoff_id = encode($1, 'hex')::uuid
                          AND instance_id = encode($2, 'hex')::uuid AND state = 2)",
                )
                .bind(handoff.as_slice())
                .bind(instance_id.as_slice())
                .fetch_one(&h.pool)
                .await?;
                assert!(
                    committed,
                    "accepted boss entry must commit the allocated handoff"
                );
            }
            eprintln!("ACTRETRY POSTGRES_CASE_COMPLETED failures={failures}");
            drop(owner);
            drop(authority);
            drop(seal);
            h.cleanup().await
        })
    })
}

async fn revoke_assignment(h: &Harness, scope: RuntimeScopeRefV1) -> TestResult {
    let RuntimeScopeRefV1::Instance {
        world_id,
        instance_id,
    } = scope
    else {
        return Err("boss allocation must be an instance".into());
    };
    sqlx::query("INSERT INTO game_control_activity_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,3)")
        .bind(world_id.as_bytes().as_slice()).bind(instance_id.as_slice()).execute(&h.pool).await?;
    let predecessor = h
        .root
        .read_runtime_scope_predecessor(scope)
        .await
        .map_err(debug)?
        .ok_or("control predecessor")?;
    let writer = RuntimeScopeAssignmentWriter::open(h.root.clone(), "sequencer-writer")
        .await
        .map_err(debug)?;
    let outcome = writer
        .submit(&AssignmentRequest {
            operation_key: OperationKey::from_bytes([219; 32]),
            actor: ControlActor::new("oteryn_test_admin").map_err(debug)?,
            command: AssignmentCommand::Revoke { scope, predecessor },
        })
        .await
        .map_err(debug)?;
    let AssignmentOutcome::Committed(receipt) = outcome else {
        return Err(format!("control revoke: {outcome:?}").into());
    };
    assert_eq!(receipt.assignment.state, AssignmentState::Revoked);
    Ok(())
}

async fn change_registration_authority(
    h: &Harness,
    scope: RuntimeScopeRefV1,
    fault: Fault,
) -> TestResult {
    match fault {
        Fault::RevokeAssignment => revoke_assignment(h, scope).await,
        Fault::RevokeNode => {
            h.root
                .revoke_node_registration(h.node.fact())
                .await
                .map_err(debug)?;
            assert!(matches!(
                h.root.require_current_node_registration(&h.node).await,
                Err(RegistrationError::NotCurrent)
            ));
            Ok(())
        }
        Fault::CorruptAssignmentHistory => {
            let changed = sqlx::query(
                "UPDATE game_runtime_scope_assignment_writer
                 SET source_revision_high_water = source_revision_high_water + 1
                 WHERE writer_id = 1",
            )
            .execute(&h.pool)
            .await?;
            assert_eq!(changed.rows_affected(), 1);
            assert!(matches!(
                h.root.read_runtime_scope_assignment(scope).await,
                Err(AssignmentError::Unavailable(
                    DurabilityError::InvalidStoredState
                ))
            ));
            Ok(())
        }
        _ => Err("expected a change to registration authority".into()),
    }
}

async fn supersede_activation(h: &Harness, scope: RuntimeScopeRefV1) -> TestResult {
    let RuntimeScopeRefV1::Channel {
        world_id,
        channel_id,
    } = scope
    else {
        return Err("expected a source Channel".into());
    };
    let previous = h
        .root
        .read_current_content_activation(world_id, channel_id)
        .await?
        .ok_or("initial activation")?;
    let next = previous
        .activation_sequence
        .checked_add(1)
        .ok_or("activation overflow")?;
    sqlx::query(
        "SELECT game_content_record_activation(
            encode($1,'hex')::uuid,encode($2,'hex')::uuid,$3::text::numeric,$4::text::numeric,$5,$6,$7
        )",
    )
    .bind(world_id.as_bytes().as_slice())
    .bind(channel_id.as_bytes().as_slice())
    .bind(next.to_string())
    .bind(previous.activation_sequence.to_string())
    .bind(previous.server_artifact_digest.as_slice())
    .bind(previous.client_artifact_digest.as_slice())
    .bind(previous.frame_binding_digest.as_slice())
    .execute(&h.pool)
    .await?;
    let current = h
        .root
        .read_current_content_activation(world_id, channel_id)
        .await?
        .ok_or("successor activation")?;
    assert_eq!(current.activation_sequence, next);
    assert_eq!(
        current.server_artifact_digest,
        previous.server_artifact_digest
    );
    assert_eq!(
        current.client_artifact_digest,
        previous.client_artifact_digest
    );
    assert_eq!(current.frame_binding_digest, previous.frame_binding_digest);
    Ok(())
}
