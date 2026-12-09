use super::super::death_ml_loss_composed_fixtures::current_fence;
use super::super::fixture::{Harness, debug, id};
use super::super::house_transfer_fixtures::{RecoverySource, prepare_owned_session};
use super::super::kill_reward_e2e_fixtures::scenario_thread::run_async;
use super::super::{Dependencies, TestResult};
use crate::content::qualify_native_entry_room;
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::foundation::{AuthenticatedTransportRefV1, MessageType, decode_wire_envelope};
use crate::gameplay_transport::connection::{
    ConnectionEnd, ControlLossResult, FirstEntryOutcome, FreshAdmissionAuthority, IDLE_LIVENESS,
    ResumeAttempt, serve_admitted,
};
use crate::gameplay_transport::paced_movement::{STEP_CALLBACK_BARRIER, StepCallback};
use crate::gameplay_transport::tcp_tls::{read_frame, write_frame};
use crate::map::boot::tests::{floor_items, floor_pins, teleport_bundle};
use oteryn_gameplay_content::content::channel_content_pin::ChannelContentPin;
use oteryn_gameplay_spell_rules::cast::STAIRHOP_COOLDOWN_KEY;
use oteryn_protocol_oteryn::world_spatial::{
    ActorPosition, COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT, DELTA_TYPE_WORLD_SPATIAL_V1,
    STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY, StepDirection, StepDisposition, decode_step_result,
    decode_world_spatial, encode_step_intent,
};
use oteryn_protocol_oteryn::{
    ClientCommandValue, CommandStatus, FoundationProtocolError, decode_command_result,
    decode_snapshot_chunk, decode_state_delta, encode_client_command,
};
use std::sync::Arc;
use std::sync::atomic::Ordering::Relaxed;
use std::time::Duration;

#[test]
fn teleport_step_landing_survives_resume_and_is_saved_on_logout() -> TestResult {
    scenario(false)
}

#[test]
fn disconnect_before_step_publication_preserves_one_teleport_and_remaining_lock() -> TestResult {
    scenario(true)
}

fn scenario(lose_ack: bool) -> TestResult {
    run_async(async move |admin| {
        let h = Harness::create_with_admission_seed(admin, "m03_reconnect", false, false).await?;
        let recovery = RecoverySource::start(&h).await?;
        prepare_owned_session(&h).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let initial = Dependencies::new()?;
        let world = initial.admitted.world_id;
        let channel = initial.admitted.channel_id;
        let room = qualify_native_entry_room(world).map_err(debug)?;
        let (bytes, load) = teleport_bundle();
        let bundle = crate::map::boot::boot(&bytes, &floor_pins(load), world, channel, floor_items)
            .map_err(debug)?;
        let cells = bundle
            .movement_cells(room.movement_cells())
            .map_err(debug)?;
        let pin = ChannelContentPin::from_activation(
            world,
            1,
            room.compiled().server_digest(),
            room.compiled().client_digest(),
            bundle.frame_binding_digest(world),
            bundle.map_revision_digest(),
            (0, 0, 8),
        );
        let server_digest = pin.server_artifact_digest();
        let client_digest = pin.client_artifact_digest();
        let deps = Dependencies::with_content(
            pin,
            room,
            crate::spell::cast::v1_spell_book().map_err(debug)?,
        )?;
        let mut owner = deps.owner(&h, &authority);
        owner.evidence = &recovery.evidence;
        owner.movement_cells = (&cells).into();
        let actor = deps.actor;
        let mut admitted = deps.admitted;
        let session = admitted.game_session_id;
        let fence = current_fence(&owner, session).await?;
        deps.runtime
            .lock()
            .await
            .bind_attacker_lease(
                actor,
                session,
                crate::foundation::CharacterLease::new(
                    crate::foundation::CharacterId::decode(fence.character_id.as_bytes())
                        .map_err(debug)?,
                    fence.character_lease_generation,
                )
                .map_err(debug)?,
            )
            .map_err(debug)?;

        {
            let mut runtime = owner.runtime.lock().await;
            runtime
                .initialize_first_entry_position(actor)
                .map_err(debug)?;
            owner
                .states
                .spell_states
                .lock()
                .await
                .initialize(
                    &runtime,
                    actor,
                    session,
                    crate::gameplay_transport::actor_spell::tests::FACTS,
                    (0, 0),
                    owner.owner_now(),
                )
                .ok_or("spell state")?;
        }
        sqlx::query("INSERT INTO game_control_scope_grants VALUES (session_user, encode($1,'hex')::uuid, encode($2,'hex')::uuid, 4)")
            .bind(world.as_bytes().as_slice()).bind(channel.as_bytes().as_slice()).execute(&h.pool).await?;
        sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid, encode($2,'hex')::uuid, 1, NULL, $3, $4, $5)")
            .bind(world.as_bytes().as_slice()).bind(channel.as_bytes().as_slice())
            .bind(server_digest.as_slice())
            .bind(client_digest.as_slice())
            .bind(bundle.frame_binding_digest(world).as_slice())
            .execute(&h.pool).await?;
        super::super::track(&owner, &deps)?;
        let store = FreshAdmissionStore::from_root(h.root.clone());
        admitted.first_entry = FirstEntryOutcome::Positioned;
        admitted.item_fence =
            crate::gameplay_transport::item_fence_of(store.current_session(session).await?);
        owner.states.command_ingress.admit(session);

        let commit_at = 300_000;
        // Crystal 201189f8 config.lua.dist:49 and src/creatures/players/player.cpp:11698-11705.
        let expires = commit_at + 2_000_000;
        owner.states.test_owner_time.store(1, Relaxed);
        owner
            .states
            .test_step_commit_time
            .store(commit_at + 1, Relaxed);
        let landing = ActorPosition {
            x: 5,
            y: 1,
            floor: 8,
        };
        let command_id = admitted.continuity.next_command_id;
        let command = encode_client_command(
            admitted.continuity.connection_generation,
            &ClientCommandValue {
                command_id,
                command_type: COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT,
                payload: &encode_step_intent(StepDirection::South),
            },
        )
        .map_err(debug)?;
        let stale = encode_client_command(
            admitted.continuity.connection_generation,
            &ClientCommandValue {
                command_id: command_id + 1,
                command_type: COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT,
                payload: &encode_step_intent(StepDirection::North),
            },
        )
        .map_err(debug)?;
        let (mut server, mut client) = tokio::io::duplex(1 << 20);
        let position_before = owner
            .runtime
            .lock()
            .await
            .read_actor_position(actor)
            .map_err(debug)?;
        let vitals = owner
            .observe_vitals(actor, session)
            .await
            .ok_or("initial vitals")?;
        let (end, applied_sequence) = if lose_ack {
            let barrier = Arc::new((tokio::sync::Notify::new(), tokio::sync::Notify::new()));
            let served = STEP_CALLBACK_BARRIER.scope(
                (StepCallback::RottenMovement, Arc::clone(&barrier)),
                Box::pin(serve_admitted(&mut server, admitted, &owner, IDLE_LIVENESS)),
            );
            tokio::pin!(served);
            write_frame(&mut client, &command).await?;
            tokio::time::timeout(Duration::from_secs(10), async {
                tokio::select! {
                    () = barrier.0.notified() => Ok(()),
                    end = &mut served => Err(format!("STEP did not reach the publication barrier: {end:?}")),
                }
            }).await??;
            assert_eq!(
                owner
                    .observe(actor)
                    .await
                    .ok_or("committed landing before publication")?
                    .actor_position,
                landing
            );
            assert!(owner.states.step_publications.contains(actor, session));
            // The actor already moved, but the receiving endpoint has seen no acknowledgement.
            drop(client);
            barrier.1.notify_one();
            (
                tokio::time::timeout(Duration::from_secs(10), served).await?,
                Some(admitted.continuity.server_sequence),
            )
        } else {
            let receive = async move {
                write_frame(&mut client, &command).await?;
                let mut acknowledged = false;
                loop {
                    let frame = read_frame(&mut client).await?;
                    let envelope = decode_wire_envelope(&frame).map_err(debug)?;
                    match envelope.message_type() {
                        MessageType::CommandResult => {
                            let reply = decode_command_result(envelope.payload()).map_err(debug)?;
                            assert_eq!(reply.command_id, command_id);
                            assert_eq!(
                                decode_step_result(reply.payload).map_err(debug)?,
                                StepDisposition::Moved
                            );
                            acknowledged = true;
                        }
                        MessageType::StateDelta => {
                            let delta = decode_state_delta(envelope.payload()).map_err(debug)?;
                            if delta.domain_id == STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY {
                                assert_eq!(delta.delta_type, DELTA_TYPE_WORLD_SPATIAL_V1);
                                assert_eq!(
                                    decode_world_spatial(delta.payload)
                                        .map_err(debug)?
                                        .actor_position,
                                    landing
                                );
                                assert!(
                                    acknowledged,
                                    "the movement acknowledgement precedes the spatial delta"
                                );
                                break;
                            }
                        }
                        _ => {}
                    }
                }
                write_frame(&mut client, &command).await?;
                loop {
                    let frame = read_frame(&mut client).await?;
                    let envelope = decode_wire_envelope(&frame).map_err(debug)?;
                    assert_ne!(
                        envelope.message_type(),
                        MessageType::StateDelta,
                        "a replay must not publish another landing"
                    );
                    if envelope.message_type() == MessageType::CommandResult {
                        let reply = decode_command_result(envelope.payload()).map_err(debug)?;
                        assert_eq!(reply.command_id, command_id);
                        assert_eq!(reply.status, CommandStatus::DuplicateReplay);
                        assert_eq!(
                            decode_step_result(reply.payload).map_err(debug)?,
                            StepDisposition::Moved
                        );
                        return Ok::<_, Box<dyn std::error::Error>>(());
                    }
                }
            };
            let (end, received) = tokio::time::timeout(Duration::from_secs(10), async {
                tokio::join!(
                    Box::pin(serve_admitted(&mut server, admitted, &owner, IDLE_LIVENESS)),
                    receive
                )
            })
            .await?;
            received?;
            (end, None)
        };
        let ConnectionEnd::AdmittedThenDisconnected(disconnected) = end else {
            return Err(format!("expected transport loss after STEP, got {end:?}").into());
        };
        assert_eq!(disconnected.continuity.next_command_id, command_id + 1);
        assert_eq!(
            owner.lose_control(disconnected, Duration::ZERO, None).await,
            ControlLossResult::Recorded
        );

        owner
            .states
            .test_owner_time
            .store(commit_at + 500_000 + 1, Relaxed);
        let token = RecoverySource::token(2)?;
        let successor = owner
            .resume(ResumeAttempt {
                game_session_id: session,
                recovery_material: token.as_bytes(),
                transport: AuthenticatedTransportRefV1::decode(&[2; 16]).map_err(debug)?,
                last_applied_server_sequence: applied_sequence
                    .unwrap_or(disconnected.continuity.server_sequence),
                supported_capabilities: &[],
            })
            .await
            .map_err(debug)?;
        assert_eq!(successor.continuity.connection_generation, 2);
        assert_eq!(successor.continuity.next_command_id, command_id + 1);
        let (mut server, mut client) = tokio::io::duplex(1 << 20);
        let read_snapshot = async move {
            loop {
                let frame = read_frame(&mut client).await?;
                let envelope = decode_wire_envelope(&frame).map_err(debug)?;
                if envelope.message_type() == MessageType::SnapshotChunk {
                    let (_, domains) = decode_snapshot_chunk(envelope.payload()).map_err(debug)?;
                    let position = domains
                        .iter()
                        .find(|d| d.domain_id == STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY)
                        .ok_or("resumed spatial snapshot")?;
                    assert_eq!(
                        decode_world_spatial(position.payload)
                            .map_err(debug)?
                            .actor_position,
                        landing
                    );
                    write_frame(&mut client, &stale).await?;
                    loop {
                        let frame = read_frame(&mut client).await?;
                        let envelope = decode_wire_envelope(&frame).map_err(debug)?;
                        assert_ne!(envelope.message_type(), MessageType::CommandResult);
                        if envelope.message_type() == MessageType::ProtocolError {
                            return Ok::<_, Box<dyn std::error::Error>>(());
                        }
                    }
                }
            }
        };
        let (end, snapshot) = tokio::time::timeout(Duration::from_secs(10), async {
            tokio::join!(
                Box::pin(serve_admitted(
                    &mut server,
                    successor,
                    &owner,
                    IDLE_LIVENESS
                )),
                read_snapshot
            )
        })
        .await?;
        snapshot?;
        assert!(matches!(
            end,
            ConnectionEnd::AdmittedThenClosed(
                _,
                FoundationProtocolError::StaleConnectionGeneration
            )
        ));
        {
            let runtime = owner.runtime.lock().await;
            let actual = runtime.read_actor_position(actor).map_err(debug)?;
            assert_eq!(actual.revision(), position_before.revision() + 1);
            let states = owner.states.spell_states.lock().await;
            assert_eq!(
                states
                    .get(&runtime, actor, session)
                    .ok_or("resumed spell state")?
                    .cooldowns
                    .group_ready_at(STAIRHOP_COOLDOWN_KEY)
                    .map(|deadline| deadline.get()),
                Some(expires)
            );
            assert_eq!(expires - owner.owner_now().get(), 1_500_000);
        }
        assert_eq!(owner.observe_vitals(actor, session).await, Some(vitals));
        use crate::gameplay_transport::logout::LogoutReply;
        use oteryn_protocol_oteryn::logout::LogoutResult;
        assert_eq!(
            owner.logout(successor).await,
            LogoutReply::Result(LogoutResult::Accepted)
        );
        let saved: (i32, i32, i16) = sqlx::query_as(
            "SELECT tile_x, tile_y, tile_floor FROM game_character_last_positions WHERE character_id=encode($1,'hex')::uuid",
        ).bind(id(41).as_slice()).fetch_one(&h.pool).await?;
        assert_eq!(saved, (landing.x, landing.y, landing.floor));
        drop(owner);
        drop(authority);
        drop(seal);
        h.cleanup().await?;
        let name = if lose_ack {
            "disconnect_before_step_publication_preserves_one_teleport_and_remaining_lock"
        } else {
            "teleport_step_landing_survives_resume_and_is_saved_on_logout"
        };
        eprintln!("POSTGRES_CASE_COMPLETED {name}");
        Ok(())
    })
}
