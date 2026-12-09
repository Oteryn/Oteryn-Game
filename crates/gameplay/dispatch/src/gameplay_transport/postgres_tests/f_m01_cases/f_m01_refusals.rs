use super::super::autowalk_fixtures::{read, send};
use super::super::fixture::{Harness, debug, join_two, run};
use super::super::{Dependencies, TestResult, prepare_current_session};
use crate::gameplay_transport::capabilities::{
    BUNDLE_WORLD_OFFERED_CAPABILITIES, SelectedCapabilities,
};
use crate::gameplay_transport::connection::{
    ConnectionEnd, FirstEntryOutcome, FreshAdmissionAuthority, IDLE_LIVENESS, serve_admitted,
};
use oteryn_protocol_oteryn::target_move::{
    COMMAND_TYPE_FOLLOW_STATE, COMMAND_TYPE_TARGET_MOVE_INTENT, TargetMoveIntent,
    encode_target_move_intent,
};
use oteryn_protocol_oteryn::world_spatial::StepDirection;
use oteryn_protocol_oteryn::{
    CommandStatus, MessageType, decode_command_result, decode_wire_envelope,
};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

#[derive(Clone, Copy)]
enum Case {
    MalformedQuery,
    RateLimit,
    StaleActor,
    TurnInPlace,
    PathTimeout,
}

#[test]
fn malformed_follow_state_query_is_rejected() -> TestResult {
    run_case(
        "malformed_follow_state_query_is_rejected",
        Case::MalformedQuery,
    )
}

#[test]
fn rate_limited_turn_and_stop_leave_actor_unchanged() -> TestResult {
    run_case(
        "rate_limited_turn_and_stop_leave_actor_unchanged",
        Case::RateLimit,
    )
}

#[test]
fn turn_and_stop_refuse_actor_after_control_loss() -> TestResult {
    run_case(
        "turn_and_stop_refuse_actor_after_control_loss",
        Case::StaleActor,
    )
}

#[test]
fn turn_commits_facing_without_a_step() -> TestResult {
    run_case("turn_commits_facing_without_a_step", Case::TurnInPlace)
}

#[test]
fn blocked_path_search_disconnects_without_moving_actor() -> TestResult {
    run_case(
        "blocked_path_search_disconnects_without_moving_actor",
        Case::PathTimeout,
    )
}

fn run_case(name: &'static str, case: Case) -> TestResult {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            run(async |admin| {
                let h =
                    Harness::create_with_admission_seed(admin, "m01_refusals", true, false).await?;
                prepare_current_session(&h).await?;
                let seal = h.recovery.seal_current().map_err(debug)?;
                let authority = h
                    .root
                    .open_character_authority(&seal)
                    .await
                    .map_err(debug)?;
                let deps = Dependencies::new()?;
                let owner = deps.owner(&h, &authority);
                deps.initialize(&owner).await;
                deps.runtime
                    .lock()
                    .await
                    .initialize_first_entry_position(deps.actor)
                    .map_err(debug)?;
                let mut admitted = deps.admitted;
                admitted.first_entry = FirstEntryOutcome::Positioned;
                admitted.continuity.selected_capabilities = SelectedCapabilities::select(
                    BUNDLE_WORLD_OFFERED_CAPABILITIES,
                    &[6, 13, 31, 64, 605],
                )
                .ok_or("target movement capabilities")?;
                assert_eq!(
                    admitted.continuity.selected_capabilities.as_slice(),
                    &[6, 13, 31, 64, 605]
                );

                let (mut server, mut client) = tokio::io::duplex(1 << 20);
                let runtime = &deps.runtime;
                let door = &deps.door;
                let movement_owner = &owner;
                let actor = deps.actor;
                let (end, result) = join_two(
                    async {
                        let end =
                            serve_admitted(&mut server, admitted, &owner, IDLE_LIVENESS).await;
                        drop(server);
                        end
                    },
                    async move {
                        loop {
                            let frame = read(&mut client).await?;
                            if decode_wire_envelope(&frame)?.message_type()
                                == MessageType::SnapshotCommit
                            {
                                break;
                            }
                        }
                        let before = runtime
                            .lock()
                            .await
                            .borrow_movement_position()
                            .read(actor)
                            .map_err(debug)?;
                        match case {
                            Case::RateLimit => {
                                let stop = encode_target_move_intent(TargetMoveIntent::Stop)
                                    .map_err(debug)?;
                                // Send the entire one-second quota in one burst.
                                let (unfreeze, wait) = std::sync::mpsc::channel::<()>();
                                let prevent_auto_advance = tokio::task::spawn_blocking(move || {
                                    let _ = wait.recv();
                                });
                                tokio::time::pause();
                                for id in 1..=25 {
                                    send(&mut client, id, COMMAND_TYPE_TARGET_MOVE_INTENT, &stop)
                                        .await?;
                                }
                                send_refused_turn_and_stop(&mut client, 26).await?;
                                for id in 1..=25 {
                                    assert_reply(&mut client, id, CommandStatus::Accepted, &[8, 1])
                                        .await?;
                                }
                                assert_refused_turn_and_stop(&mut client, 26).await?;
                                tokio::time::resume();
                                drop(unfreeze);
                                prevent_auto_advance.await?;
                            }
                            Case::StaleActor => {
                                let stop = encode_target_move_intent(TargetMoveIntent::Stop)
                                    .map_err(debug)?;
                                send(&mut client, 1, COMMAND_TYPE_TARGET_MOVE_INTENT, &stop)
                                    .await?;
                                assert_reply(&mut client, 1, CommandStatus::Accepted, &[8, 1])
                                    .await?;
                                runtime
                                    .lock()
                                    .await
                                    .record_control_loss(
                                        actor,
                                        admitted.game_session_id,
                                        crate::foundation::ControlLossMark {
                                            epoch: 1,
                                            grace_deadline: i64::MAX,
                                        },
                                    )
                                    .map_err(debug)?;
                                // The live transport's controller gate closes first. Also
                                // probe both owner operations with the same revoked actor.
                                assert!(
                                    !movement_owner
                                        .turn_actor(
                                            actor,
                                            admitted.game_session_id,
                                            StepDirection::North
                                        )
                                        .await
                                );
                                assert!(
                                    !movement_owner
                                        .turn_actor_valid(actor, admitted.game_session_id)
                                        .await
                                );
                                let turn = encode_target_move_intent(TargetMoveIntent::Turn(
                                    StepDirection::North,
                                ))
                                .map_err(debug)?;
                                send(&mut client, 2, COMMAND_TYPE_TARGET_MOVE_INTENT, &turn)
                                    .await?;
                                assert_disconnected(&mut client).await?;
                            }
                            Case::PathTimeout => {
                                let start = before.position();
                                let walk = encode_target_move_intent(TargetMoveIntent::Walk(
                                    oteryn_protocol_oteryn::world_spatial::ActorPosition {
                                        x: start.x + 1,
                                        y: start.y,
                                        floor: start.floor,
                                    },
                                ))
                                .map_err(debug)?;
                                // Hold the entry-room door collision input. The controller
                                // check does not take this lock, and path search does.
                                let hold = door.lock().await;
                                send(&mut client, 1, COMMAND_TYPE_TARGET_MOVE_INTENT, &walk)
                                    .await?;
                                assert_disconnected(&mut client).await?;
                                drop(hold);
                            }
                            Case::TurnInPlace => {
                                // Crystal 201189f8 src/game/game.cpp:6480-6495 calls
                                // internalCreatureTurn without moving the player.
                                let turn = encode_target_move_intent(TargetMoveIntent::Turn(
                                    StepDirection::West,
                                ))
                                .map_err(debug)?;
                                send(&mut client, 1, COMMAND_TYPE_TARGET_MOVE_INTENT, &turn)
                                    .await?;
                                assert_reply(&mut client, 1, CommandStatus::Accepted, &[8, 1])
                                    .await?;
                            }
                            Case::MalformedQuery => {
                                send(&mut client, 1, COMMAND_TYPE_FOLLOW_STATE, &[8, 1]).await?;
                                assert_reply(&mut client, 1, CommandStatus::Rejected, &[]).await?;
                                send(&mut client, 2, COMMAND_TYPE_FOLLOW_STATE, &[]).await?;
                                assert_reply(&mut client, 2, CommandStatus::Accepted, &[]).await?;
                            }
                        }
                        let after = runtime
                            .lock()
                            .await
                            .borrow_movement_position()
                            .read(actor)
                            .map_err(debug)?;
                        if matches!(case, Case::TurnInPlace) {
                            assert_eq!(after.position(), before.position());
                            assert_eq!(
                                after.last_translation_revision(),
                                before.last_translation_revision()
                            );
                            assert_eq!(after.revision(), before.revision() + 1);
                            assert_eq!(
                                after.facing(),
                                Some(crate::foundation::MovementFacing::West)
                            );
                        } else {
                            assert_eq!(after, before);
                        }
                        if !matches!(case, Case::PathTimeout | Case::StaleActor) {
                            client.shutdown().await?;
                        }
                        Ok::<(), Box<dyn std::error::Error>>(())
                    },
                )
                .await;
                result?;
                if matches!(case, Case::StaleActor) {
                    assert!(
                        matches!(end, ConnectionEnd::AdmittedThenControlLost(_)),
                        "{end:?}"
                    );
                } else {
                    assert!(
                        matches!(end, ConnectionEnd::AdmittedThenDisconnected(_)),
                        "{end:?}"
                    );
                }
                if matches!(case, Case::PathTimeout) {
                    let ConnectionEnd::AdmittedThenDisconnected(retained) = end else {
                        return Err(format!("path timeout ended as {end:?}").into());
                    };
                    let before = runtime
                        .lock()
                        .await
                        .borrow_movement_position()
                        .read(actor)
                        .map_err(debug)?;
                    let (mut server, mut client) = tokio::io::duplex(1 << 20);
                    let (next, observed) = join_two(
                        serve_admitted(&mut server, retained, &owner, IDLE_LIVENESS),
                        async move {
                            // Observe one liveness tick with the path input unlocked.
                            // A surviving route would have time to issue its first step.
                            loop {
                                let frame = read(&mut client).await?;
                                if decode_wire_envelope(&frame)?.message_type()
                                    == MessageType::LivenessProbe
                                {
                                    break;
                                }
                            }
                            let after = runtime
                                .lock()
                                .await
                                .borrow_movement_position()
                                .read(actor)
                                .map_err(debug)?;
                            assert_eq!(after, before, "a timed-out route survived the connection");
                            client.shutdown().await?;
                            Ok::<(), Box<dyn std::error::Error>>(())
                        },
                    )
                    .await;
                    observed?;
                    assert!(
                        matches!(next, ConnectionEnd::AdmittedThenDisconnected(_)),
                        "{next:?}"
                    );
                }
                drop(owner);
                drop(authority);
                drop(seal);
                h.cleanup().await?;
                println!("POSTGRES_CASE_COMPLETED {name}");
                Ok(())
            })
            .map_err(|error| error.to_string())
        })?
        .join()
        .unwrap_or_else(|failure| std::panic::resume_unwind(failure))
        .map_err(Into::into)
}

async fn assert_disconnected(client: &mut tokio::io::DuplexStream) -> TestResult {
    let closed = tokio::time::timeout(Duration::from_secs(15), client.read_u32()).await?;
    assert_eq!(
        closed.err().map(|error| error.kind()),
        Some(std::io::ErrorKind::UnexpectedEof)
    );
    Ok(())
}

async fn send_refused_turn_and_stop(client: &mut tokio::io::DuplexStream, id: u64) -> TestResult {
    let turn =
        encode_target_move_intent(TargetMoveIntent::Turn(StepDirection::North)).map_err(debug)?;
    let stop = encode_target_move_intent(TargetMoveIntent::Stop).map_err(debug)?;
    send(client, id, COMMAND_TYPE_TARGET_MOVE_INTENT, &turn).await?;
    send(client, id + 1, COMMAND_TYPE_TARGET_MOVE_INTENT, &stop).await
}

async fn assert_refused_turn_and_stop(client: &mut tokio::io::DuplexStream, id: u64) -> TestResult {
    assert_reply(client, id, CommandStatus::Rejected, &[8, 3]).await?;
    assert_reply(client, id + 1, CommandStatus::Rejected, &[8, 3]).await
}

async fn assert_reply(
    client: &mut tokio::io::DuplexStream,
    id: u64,
    status: CommandStatus,
    payload: &[u8],
) -> TestResult {
    loop {
        let frame = read(client).await?;
        let envelope = decode_wire_envelope(&frame)?;
        if envelope.message_type() == MessageType::CommandResult {
            let result = decode_command_result(envelope.payload())?;
            assert_eq!(result.command_id, id);
            assert_eq!(result.status, status, "command {id}");
            assert_eq!(result.payload, payload, "command {id}");
            return Ok(());
        }
    }
}
