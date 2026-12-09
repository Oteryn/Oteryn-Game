use super::super::autowalk_fixtures::read;
use super::super::fixture::{Harness, debug, id, join_two, run};
use super::super::house_transfer_fixtures::{RecoverySource, prepare_owned_session};
use super::super::{Dependencies, TestResult, track};
use crate::durability::DurabilityRoot;
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::foundation::{
    AuthenticatedTransportRefV1, GameSessionId, MovementFacing, MovementLocalPosition,
};
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::{
    AdmittedSession, ConnectionEnd, ControlLossResult, FirstEntryOutcome, FreshAdmissionAuthority,
    IDLE_LIVENESS, ResumeAttempt, serve_admitted,
};
use crate::gameplay_transport::tcp_tls::write_frame;
use oteryn_protocol_oteryn::target_move::{
    COMMAND_TYPE_TARGET_MOVE_INTENT, TargetMoveIntent, encode_target_move_intent,
};
use oteryn_protocol_oteryn::world_spatial::{ActorPosition, StepDirection};
use oteryn_protocol_oteryn::world_spatial_entities::{
    EntityRef, decode_world_spatial_entities_delta_with_item_handles,
    decode_world_spatial_entities_snapshot_with_item_handles,
};
use oteryn_protocol_oteryn::{
    ClientCommandValue, CommandStatus, FoundationProtocolError, MessageType, decode_command_result,
    decode_snapshot_chunk, decode_state_delta, decode_wire_envelope, encode_client_command,
};
use std::time::Duration;
use tokio::io::{AsyncWriteExt, DuplexStream};

#[test]
fn disconnect_after_settled_walk_preserves_cell_in_postgres_and_join_snapshot() -> TestResult {
    movement_case(
        "disconnect_after_settled_walk_preserves_cell_in_postgres_and_join_snapshot",
        false,
    )
}

#[test]
fn lost_walk_ack_replays_after_resume_without_restarting_walk() -> TestResult {
    movement_case(
        "lost_walk_ack_replays_after_resume_without_restarting_walk",
        true,
    )
}

fn movement_case(name: &'static str, lose_ack: bool) -> TestResult {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            run(async |admin| {
                let h =
                    Harness::create_with_admission_seed(admin, "m01_resume", true, false).await?;
                let recovery = RecoverySource::start(&h).await?;
                prepare_owned_session(&h).await?;
                let seal = h.recovery.seal_current().map_err(debug)?;
                let authority = h
                    .root
                    .open_character_authority(&seal)
                    .await
                    .map_err(debug)?;
                let world = crate::foundation::WorldId::decode(&id(42)).map_err(debug)?;
                let room = crate::content::qualify_native_entry_room(world).map_err(debug)?;
                let start = room.entry_start();
                let pin = crate::content::channel_content_pin::ChannelContentPin::from_activation(
                    world,
                    1,
                    room.compiled().server_digest(),
                    room.compiled().client_digest(),
                    room.frame_binding().digest(),
                    room.map_revision_digest(),
                    (start.x, start.y, start.floor),
                );
                let deps = Dependencies::with_content(
                    pin,
                    room,
                    crate::spell::cast::v1_spell_book().map_err(debug)?,
                )?;
                let mut owner = deps.owner(&h, &authority);
                owner.evidence = &recovery.evidence;
                deps.initialize(&owner).await;
                deps.runtime
                    .lock()
                    .await
                    .initialize_first_entry_position(deps.actor)
                    .map_err(debug)?;
                track(&owner, &deps)?;
                let mut admitted = deps.admitted;
                let current = FreshAdmissionStore::from_root(h.root.clone())
                    .current_session(admitted.game_session_id)
                    .await?;
                admitted.item_fence = crate::gameplay_transport::item_fence_of(current);
                deps.runtime
                    .lock()
                    .await
                    .bind_attacker_lease(
                        deps.actor,
                        admitted.game_session_id,
                        current.current_character_lease(),
                    )
                    .map_err(debug)?;

                assert!(admitted.item_fence.is_some());
                admitted.first_entry = FirstEntryOutcome::Positioned;
                let supported = [6, 13, 31, 64];
                admitted.continuity.selected_capabilities =
                    SelectedCapabilities::select(owner.offered_capabilities(), &supported)
                        .ok_or("target movement capabilities")?;

                let (mut server, mut client) = tokio::io::duplex(1 << 20);
                let (end, walked) = join_two(
                    DurabilityRoot::with_holder_owner(serve_admitted(
                        &mut server,
                        admitted,
                        &owner,
                        IDLE_LIVENESS,
                    )),
                    async move {
                        let (origin, join_sequence) = snapshot(&mut client).await?;
                        let first = ActorPosition {
                            x: origin.x + 1,
                            ..origin
                        };
                        let goal = if lose_ack {
                            ActorPosition {
                                x: first.x + 1,
                                ..first
                            }
                        } else {
                            first
                        };
                        let walk = encode_target_move_intent(TargetMoveIntent::Walk(goal))
                            .map_err(debug)?;
                        send(&mut client, admitted, 1, &walk).await?;
                        if !lose_ack {
                            reply(&mut client, 1, CommandStatus::Accepted, &[8, 1], origin).await?;
                        }
                        loop {
                            let frame = read(&mut client).await?;
                            let envelope = decode_wire_envelope(&frame)?;
                            if let Some(at) =
                                spatial_delta(envelope.message_type(), envelope.payload())?
                            {
                                assert_eq!(at, first);
                                break;
                            }
                        }
                        client.shutdown().await?;
                        Ok::<_, Box<dyn std::error::Error>>((first, join_sequence, walk))
                    },
                )
                .await;
                let (settled, join_sequence, walk) = walked?;
                let ConnectionEnd::AdmittedThenDisconnected(retained) = end else {
                    return Err(format!("walk ended as {end:?}").into());
                };
                let local = deps
                    .runtime
                    .lock()
                    .await
                    .borrow_movement_position()
                    .read(deps.actor)
                    .map_err(debug)?
                    .position();
                assert_eq!(
                    (local.x, local.y, local.floor),
                    (settled.x, settled.y, settled.floor)
                );
                assert_eq!(owner.write_due_last_positions(true).await, 0);
                let persisted: (i32, i32, i16) = sqlx::query_as(
                    "SELECT tile_x,tile_y,tile_floor FROM game_character_last_positions
                     WHERE character_id=encode($1,'hex')::uuid",
                )
                .bind(id(41).as_slice())
                .fetch_one(&h.pool)
                .await?;
                assert_eq!(persisted, (local.x, local.y, local.floor));

                assert_eq!(
                    owner.lose_control(retained, Duration::ZERO, None).await,
                    ControlLossResult::Recorded
                );
                let token = RecoverySource::token(2)?;
                let mut resumed = owner
                    .resume(ResumeAttempt {
                        game_session_id: retained.game_session_id,
                        recovery_material: token.as_bytes(),
                        transport: AuthenticatedTransportRefV1::decode(&[2; 16]).map_err(debug)?,
                        last_applied_server_sequence: if lose_ack {
                            // Acknowledge through the original join only. The walk receipt
                            // passed the transport but was lost before the client's command owner.
                            join_sequence
                        } else {
                            retained.continuity.server_sequence
                        },
                        supported_capabilities: &supported,
                    })
                    .await
                    .map_err(debug)?;
                assert_eq!(resumed.continuity.connection_generation, 2);

                if lose_ack {
                    let target = {
                        let mut runtime = deps.runtime.lock().await;
                        let reservation = runtime
                            .reserve_fresh_session(GameSessionId::decode(&id(77)).map_err(debug)?)
                            .map_err(debug)?;
                        let target = runtime.commit_fresh_session(reservation).map_err(debug)?;
                        runtime
                            .initialize_pinned_test_position(
                                target,
                                MovementLocalPosition {
                                    x: local.x + 2,
                                    ..local
                                },
                            )
                            .map_err(debug)?;
                        let census = runtime.visible_entities();
                        let player = census
                            .players
                            .iter()
                            .find(|player| player.actor == target)
                            .ok_or("visible follow target")?;
                        EntityRef {
                            identity: target.placement_identity(),
                            generation: player.generation,
                        }
                    };
                    for intent in [
                        TargetMoveIntent::Turn(StepDirection::North),
                        TargetMoveIntent::Follow(target),
                    ] {
                        let (mut server, mut client) = tokio::io::duplex(1 << 20);
                        let payload = encode_target_move_intent(intent).map_err(debug)?;
                        let before = deps
                            .runtime
                            .lock()
                            .await
                            .borrow_movement_position()
                            .read(deps.actor)
                            .map_err(debug)?;
                        let (end, result) = join_two(
                            async {
                                let end =
                                    serve_admitted(&mut server, resumed, &owner, IDLE_LIVENESS)
                                        .await;
                                drop(server);
                                end
                            },
                            async move {
                                assert_eq!(snapshot(&mut client).await?.0, settled);
                                send(&mut client, retained, 2, &payload).await?;
                                let frame = read(&mut client).await?;
                                assert_eq!(
                                    decode_wire_envelope(&frame)?.message_type(),
                                    MessageType::ProtocolError
                                );
                                Ok::<(), Box<dyn std::error::Error>>(())
                            },
                        )
                        .await;
                        result?;
                        let ConnectionEnd::AdmittedThenClosed(
                            after,
                            FoundationProtocolError::StaleConnectionGeneration,
                        ) = end
                        else {
                            return Err(format!("stale movement ended as {end:?}").into());
                        };
                        let current = deps
                            .runtime
                            .lock()
                            .await
                            .borrow_movement_position()
                            .read(deps.actor)
                            .map_err(debug)?;
                        assert_eq!(current, before);
                        resumed = after;
                    }
                }
                let (mut server, mut client) = tokio::io::duplex(1 << 20);
                let (end, result) = join_two(
                    DurabilityRoot::with_holder_owner(serve_admitted(
                        &mut server,
                        resumed,
                        &owner,
                        IDLE_LIVENESS,
                    )),
                    async move {
                        assert_eq!(snapshot(&mut client).await?.0, settled);
                        if lose_ack {
                            send(&mut client, resumed, 1, &walk).await?;
                            reply(
                                &mut client,
                                1,
                                CommandStatus::DuplicateReplay,
                                &[8, 1],
                                settled,
                            )
                            .await?;
                            // A real liveness probe is an observation barrier after the
                            // old walk's next step would have been eligible.
                            loop {
                                let frame = read(&mut client).await?;
                                let envelope = decode_wire_envelope(&frame)?;
                                if let Some(current) =
                                    spatial_delta(envelope.message_type(), envelope.payload())?
                                {
                                    assert_eq!(
                                        current, settled,
                                        "the replay restarted the old walk"
                                    );
                                }
                                if envelope.message_type() == MessageType::LivenessProbe {
                                    break;
                                }
                            }
                            let turn = encode_target_move_intent(TargetMoveIntent::Turn(
                                StepDirection::West,
                            ))
                            .map_err(debug)?;
                            send(&mut client, resumed, 2, &turn).await?;
                            reply(&mut client, 2, CommandStatus::Accepted, &[8, 1], settled)
                                .await?;
                        }
                        client.shutdown().await?;
                        Ok::<(), Box<dyn std::error::Error>>(())
                    },
                )
                .await;
                result?;
                assert!(
                    matches!(end, ConnectionEnd::AdmittedThenDisconnected(_)),
                    "{end:?}"
                );
                assert_eq!(
                    deps.runtime
                        .lock()
                        .await
                        .borrow_movement_position()
                        .read(deps.actor)
                        .map_err(debug)?
                        .position(),
                    local
                );
                if lose_ack {
                    assert_eq!(
                        deps.runtime
                            .lock()
                            .await
                            .borrow_movement_position()
                            .read(deps.actor)
                            .map_err(debug)?
                            .facing(),
                        Some(MovementFacing::West)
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

async fn send(
    client: &mut DuplexStream,
    admitted: AdmittedSession,
    id: u64,
    payload: &[u8],
) -> TestResult {
    let frame = encode_client_command(
        admitted.continuity.connection_generation,
        &ClientCommandValue {
            command_id: id,
            command_type: COMMAND_TYPE_TARGET_MOVE_INTENT,
            payload,
        },
    )?;
    write_frame(client, &frame).await?;
    Ok(())
}

fn spatial_delta(kind: MessageType, payload: &[u8]) -> TestResult<Option<ActorPosition>> {
    if kind == MessageType::StateDelta {
        let delta = decode_state_delta(payload)?;
        if delta.domain_id == 1 {
            return Ok(Some(
                decode_world_spatial_entities_delta_with_item_handles(delta.payload)
                    .map_err(debug)?
                    .actor_position,
            ));
        }
    }
    Ok(None)
}

async fn snapshot(client: &mut DuplexStream) -> TestResult<(ActorPosition, u64)> {
    let mut position = None;
    loop {
        let frame = read(client).await?;
        let envelope = decode_wire_envelope(&frame)?;
        if envelope.message_type() == MessageType::SnapshotChunk {
            for domain in decode_snapshot_chunk(envelope.payload())?.1 {
                if domain.domain_id == 1 {
                    let spatial =
                        decode_world_spatial_entities_snapshot_with_item_handles(domain.payload)
                            .map_err(debug)?;
                    position = Some(spatial.actor_position);
                }
            }
        }
        if envelope.message_type() == MessageType::SnapshotCommit {
            return Ok((
                position.ok_or("spatial join snapshot absent")?,
                envelope.server_sequence(),
            ));
        }
    }
}

async fn reply(
    client: &mut DuplexStream,
    id: u64,
    status: CommandStatus,
    payload: &[u8],
    at: ActorPosition,
) -> TestResult {
    loop {
        let frame = read(client).await?;
        let envelope = decode_wire_envelope(&frame)?;
        if let Some(current) = spatial_delta(envelope.message_type(), envelope.payload())? {
            assert_eq!(current, at);
        }
        if envelope.message_type() == MessageType::CommandResult {
            let result = decode_command_result(envelope.payload())?;
            assert_eq!(result.command_id, id);
            assert_eq!(result.status, status);
            assert_eq!(result.payload, payload);
            return Ok(());
        }
    }
}
