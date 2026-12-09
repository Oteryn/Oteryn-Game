use super::super::TestResult;
use super::super::e2e_eqp_wire::publish_loss;
use super::super::fixture::debug;
use super::super::house_transfer_fixtures::{
    RecoverySource, prepare_owned_session, resume_same_session,
};
use super::super::loop_monster_fixtures::fixture::{dependencies, run_case};
use super::super::srx3_native_source_cast_fixtures::drain_ready_monster_melee_at;
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::gameplay_transport::{
    ComposedFreshAdmission,
    capabilities::{BUNDLE_WORLD_OFFERED_CAPABILITIES, SelectedCapabilities},
    connection::{AdmittedSession, ConnectionEnd, IDLE_LIVENESS, serve_admitted},
    item_fence_of,
    last_position::AdmissionPosition,
    tcp_tls::write_frame,
};
use oteryn_protocol_oteryn::{
    ClientCommandValue, CommandStatus, FoundationProtocolError, MessageType, actor_spell, attack,
    decode_command_result, decode_snapshot_chunk, decode_wire_envelope,
    encode_client_command_for_session,
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

#[test]
fn w01c_successor_observes_committed_melee_damage_once_when_the_update_was_lost() -> TestResult {
    run_case(async |harness| {
        prepare_owned_session(harness).await?;
        let recovery = RecoverySource::start(harness).await?;
        let seal = harness.recovery.seal_current().map_err(debug)?;
        let authority = harness
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let world =
            crate::foundation::WorldId::decode(&super::super::fixture::id(42)).map_err(debug)?;
        let (controller, pin) =
            crate::content::native_gameplay::test_support::activated_loop_monster(world, false);
        let active = controller.active().ok_or("active native generation")?;
        let (deps, _) = dependencies(active, &pin)?;
        let mut owner = deps.owner(harness, &authority);
        owner.evidence = &recovery.evidence;
        owner.active_generation = Some(active);
        owner.movement_cells = deps.room.movement_cells().into();
        let mut prior = deps.admitted;
        prior.runtime_actor = Some(deps.actor);
        prior.continuity.selected_capabilities =
            SelectedCapabilities::select(BUNDLE_WORLD_OFFERED_CAPABILITIES, &[6, 17])
                .ok_or("native attack capability selection")?;
        assert!(
            prior
                .continuity
                .selected_capabilities
                .contains(attack::CAPABILITY_ATTACK_V1)
        );
        let session = prior.game_session_id;
        let actor = prior.runtime_actor.ok_or("admitted actor")?;
        prior.item_fence = item_fence_of(
            FreshAdmissionStore::from_root(harness.root.clone())
                .current_session_at(session)
                .await?
                .0,
        );
        let item_fence = prior.item_fence.ok_or("admitted Character fence")?;
        let lease = crate::foundation::CharacterLease::new(
            crate::foundation::CharacterId::decode(item_fence.character_id.as_bytes())
                .map_err(debug)?,
            item_fence.character_lease_generation,
        )
        .map_err(debug)?;
        owner
            .runtime
            .lock()
            .await
            .bind_attacker_lease(actor, session, lease)
            .map_err(debug)?;
        prior.first_entry = crate::gameplay_transport::connection::FirstEntryOutcome::Positioned;
        owner.states.command_ingress.admit(session);
        deps.initialize_player(&owner, actor, session).await;
        let fence = owner
            .current_monk_fence(session)
            .await
            .map_err(debug)?
            .ok_or("vitals save fence")?;
        assert!(owner.track_restored(session, actor, &AdmissionPosition::FirstLogin, fence));

        let original = vitals(&owner, prior).await?;
        let start = owner.owner_now().get() + 10_000_000;
        let mut committed = None;
        for tick in 0..32 {
            let now = start + tick * 1_000_000;
            drain_ready_monster_melee_at(&owner, now).await?;
            let after = vitals(&owner, prior).await?;
            if after != original {
                assert!((1..=8).contains(&(original.0 - after.0)));
                assert_eq!(after.1, original.1 + 1);
                committed = Some((now, after));
                break;
            }
        }
        let (hit_at, after_hit) = committed.ok_or("the Rat committed a positive native hit")?;
        assert_eq!(owner.write_due_last_positions(true).await, 0);
        let durable = sqlx::query_as::<_, (i64, i64)>(
            "SELECT health::bigint, write_sequence::bigint FROM game_character_last_positions WHERE character_id = encode($1,'hex')::uuid",
        )
        .bind(super::super::fixture::id(41).as_slice())
        .fetch_one(&harness.pool)
        .await?;
        assert_eq!(durable.0, i64::from(after_hit.0));

        let command_id = prior.continuity.next_command_id;
        let (prior, sent) = attack_cancel_without_ack(&owner, prior, command_id).await?;
        assert_eq!(prior.continuity.next_command_id, command_id + 1);
        assert_cancel(&sent, command_id, CommandStatus::Accepted)?;

        // Cut over after the HP commit and without acknowledging the cancel reply.
        publish_loss(&owner, prior).await?;
        let token = RecoverySource::token(93)?;
        let successor = resume_same_session(
            &owner,
            session,
            &token,
            93,
            prior.continuity.selected_capabilities.as_slice(),
        )
        .await?;
        assert_eq!(
            successor.continuity.connection_generation,
            prior.continuity.connection_generation + 1
        );
        assert_eq!(successor.runtime_actor, prior.runtime_actor);
        assert_eq!(vitals(&owner, successor).await?, after_hit);

        // A second owner turn at the original attack deadline cannot charge the
        // successor again, even though the old connection acknowledged no update.
        drain_ready_monster_melee_at(&owner, hit_at).await?;
        assert_eq!(vitals(&owner, successor).await?, after_hit);
        let (replayed, frames) = attack_cancel_without_ack(&owner, successor, command_id).await?;
        assert_cancel(&frames, command_id, CommandStatus::DuplicateReplay)?;
        assert_eq!(replayed.continuity.next_command_id, command_id + 1);
        assert_eq!(vitals(&owner, replayed).await?, after_hit);
        let mut wire_health = Vec::new();
        for frame in &frames {
            let envelope = decode_wire_envelope(frame).map_err(debug)?;
            assert_eq!(
                envelope.connection_generation(),
                successor.continuity.connection_generation
            );
            if envelope.message_type() == MessageType::CommandResult {
                assert_eq!(
                    wire_health,
                    [after_hit.0],
                    "the successor sees committed HP before the replay reply"
                );
            }
            if envelope.message_type() == MessageType::SnapshotChunk {
                let (_, domains) = decode_snapshot_chunk(envelope.payload()).map_err(debug)?;
                for domain in domains {
                    if domain.domain_id == actor_spell::STATE_DOMAIN_ACTOR_VITALS {
                        wire_health.push(
                            actor_spell::decode_actor_vitals(domain.payload)
                                .map_err(debug)?
                                .health,
                        );
                    }
                }
            }
        }
        assert_eq!(wire_health, [after_hit.0]);
        replay_successor_snapshot(successor, &frames, after_hit.0).await?;
        let (end, refused) = drive_attack_cancel(
            &owner,
            replayed,
            replayed.continuity.next_command_id,
            prior.continuity.connection_generation,
        )
        .await?;
        assert!(matches!(
            end,
            ConnectionEnd::AdmittedThenClosed(current, FoundationProtocolError::StaleConnectionGeneration)
                if current.continuity.next_command_id == command_id + 1
        ));
        for bytes in refused {
            assert_ne!(
                decode_wire_envelope(&bytes).map_err(debug)?.message_type(),
                MessageType::CommandResult,
                "an older connection cannot execute a fresh attack intent"
            );
        }
        assert_eq!(vitals(&owner, replayed).await?, after_hit);
        let saved = sqlx::query_as::<_, (i64, i64)>(
            "SELECT health::bigint, write_sequence::bigint FROM game_character_last_positions WHERE character_id = encode($1,'hex')::uuid",
        )
        .bind(super::super::fixture::id(41).as_slice())
        .fetch_one(&harness.pool)
        .await?;
        assert_eq!(saved, durable);
        eprintln!(
            "POSTGRES_CASE_COMPLETED w01c_successor_observes_committed_melee_damage_once_when_the_update_was_lost"
        );
        Ok(())
    })
}

async fn vitals(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult<(u32, u64)> {
    let runtime = owner.runtime.lock().await;
    let states = owner.states.spell_states.lock().await;
    let actor = admitted.runtime_actor.ok_or("admitted actor")?;
    let state = states
        .get(&runtime, actor, admitted.game_session_id)
        .ok_or("admitted player vitals")?;
    Ok((state.vitals().health, state.revision()))
}

async fn attack_cancel_without_ack(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    command_id: u64,
) -> TestResult<(AdmittedSession, Vec<Vec<u8>>)> {
    let (end, frames) = drive_attack_cancel(
        owner,
        admitted,
        command_id,
        admitted.continuity.connection_generation,
    )
    .await?;
    Ok((
        super::super::e2e_eqp_wire::disconnected(end, "attack cancellation")?,
        frames,
    ))
}

async fn drive_attack_cancel(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    command_id: u64,
    generation: u64,
) -> TestResult<(ConnectionEnd, Vec<Vec<u8>>)> {
    let body = attack::encode_attack_target_intent(None).map_err(debug)?;
    let command = encode_client_command_for_session(
        generation,
        &ClientCommandValue {
            command_id,
            command_type: attack::COMMAND_TYPE_ATTACK_TARGET_INTENT,
            payload: &body,
        },
        admitted.game_session_id.as_bytes(),
    )
    .map_err(debug)?;
    let (server, mut client) = tokio::io::duplex(64 << 10);
    let mut server = super::super::wire_ready_fixtures::ready_input(server, owner.root);
    let serving = async {
        let result = serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS).await;
        drop(server);
        result
    };
    let driving = async {
        write_frame(&mut client, &command).await?;
        client.shutdown().await?;
        let mut bytes = Vec::new();
        client.read_to_end(&mut bytes).await?;
        let mut frames = Vec::new();
        let mut remaining = bytes.as_slice();
        while !remaining.is_empty() {
            let (size, body) = remaining
                .split_at_checked(4)
                .ok_or("truncated frame header")?;
            let length = u32::from_be_bytes(size.try_into()?) as usize;
            let (frame, tail) = body
                .split_at_checked(length)
                .ok_or("truncated frame body")?;
            frames.push(frame.to_vec());
            remaining = tail;
        }
        Ok::<_, Box<dyn std::error::Error>>(frames)
    };
    let (end, frames) = tokio::time::timeout(
        std::time::Duration::from_secs(10),
        super::super::fixture::join_two(serving, driving),
    )
    .await?;
    Ok((end, frames?))
}

fn assert_cancel(frames: &[Vec<u8>], command_id: u64, status: CommandStatus) -> TestResult {
    let mut outcomes = Vec::new();
    for bytes in frames {
        let envelope = decode_wire_envelope(bytes).map_err(debug)?;
        if envelope.message_type() == MessageType::CommandResult {
            let result = decode_command_result(envelope.payload()).map_err(debug)?;
            outcomes.push((
                result.command_id,
                result.status,
                attack::decode_attack_intent_result(result.payload).map_err(debug)?,
            ));
        }
    }
    assert_eq!(
        outcomes,
        [(command_id, status, attack::AttackIntentDisposition::Ok)]
    );
    Ok(())
}

async fn replay_successor_snapshot(
    admitted: AdmittedSession,
    original_frames: &[Vec<u8>],
    expected_health: u32,
) -> TestResult {
    use oteryn_protocol_oteryn::{ServerAcceptedValue, encode_server_accepted};
    use oteryn_session::{Admission, Session, SessionEvent};
    use std::time::Duration;

    let fence = admitted.item_fence.ok_or("successor Character fence")?;
    let selected = admitted.continuity.selected_capabilities.as_slice();
    let (client, mut peer) = tokio::io::duplex(64 << 10);
    let send = async {
        let bootstrap = oteryn_session::read_frame(&mut peer).await?;
        assert_eq!(
            decode_wire_envelope(&bootstrap)
                .map_err(debug)?
                .message_type(),
            MessageType::ClientBootstrap
        );
        // Only the test peer's acceptance is scripted. The snapshot frames
        // remain the original envelopes written by the production connection.
        let accepted = encode_server_accepted(&ServerAcceptedValue {
            game_session_id: admitted.game_session_id,
            world_id: admitted.world_id,
            channel_id: admitted.channel_id,
            connection_generation: admitted.continuity.connection_generation,
            current_server_sequence: admitted.continuity.server_sequence,
            next_command_id: admitted.continuity.next_command_id,
            schema_revision: 1,
            selected_capabilities: selected,
        })
        .map_err(debug)?;
        oteryn_session::write_frame(&mut peer, &accepted).await?;
        for original in original_frames {
            let envelope = decode_wire_envelope(original).map_err(debug)?;
            oteryn_session::write_frame(&mut peer, original).await?;
            if envelope.message_type() == MessageType::SnapshotCommit {
                return Ok(());
            }
        }
        Err("the captured join snapshot has no commit".into())
    };
    let receive = async {
        let mut view = Session::admit(
            client,
            Admission {
                appearance_items: None,
                schema_revision: 1,
                character_id: oteryn_protocol_oteryn::CharacterId::decode(
                    fence.character_id.as_bytes(),
                )
                .map_err(debug)?,
                admission_material: b"w01c snapshot replay",
                client_build_id: "w01c-replay",
                supported_capabilities: selected,
                deadline: Duration::from_secs(5),
            },
        )
        .await?;
        assert_eq!(
            view.actor_vitals().map(|vitals| vitals.health),
            Some(expected_health)
        );
        assert!(
            view.take_events()
                .iter()
                .all(|event| !matches!(event, SessionEvent::Presentation(_)))
        );
        Ok::<(), Box<dyn std::error::Error>>(())
    };
    let (sent, received): (TestResult, _) = tokio::time::timeout(
        Duration::from_secs(10),
        super::super::fixture::join_two(send, receive),
    )
    .await?;
    sent?;
    received
}
