use super::house_transfer_fixtures::{RecoverySource, prepare_owned_session};
use super::kill_reward_e2e_fixtures::scenario_thread::run_async;
use super::{Dependencies, FreshAdmissionStore, Harness, TestResult, debug, fence};
use crate::content::channel_content_pin::ChannelContentPin;
use crate::foundation::{AuthenticatedTransportRefV1, FoundationProtocolError};
use crate::gameplay_transport::connection::{
    ConnectionEnd, ControlLossResult, FirstEntryOutcome, FreshAdmissionAuthority, IDLE_LIVENESS,
    ResumeAttempt, serve_admitted,
};
use crate::gameplay_transport::tcp_tls::{read_frame, write_frame};
use oteryn_protocol_oteryn::world_object::{
    COMMAND_TYPE_USE_INTENT, STATE_DOMAIN_WORLD_OBJECT_OVERLAY, UseDisposition,
    WorldObjectOverlayEntry, WorldObjectTarget, decode_use_result,
    decode_world_object_overlay_delta, decode_world_object_overlay_snapshot, encode_use_intent,
};
use oteryn_protocol_oteryn::{
    ClientCommandValue, CommandStatus, MessageType, decode_command_result, decode_snapshot_chunk,
    decode_state_delta, decode_wire_envelope, encode_client_command,
};
use std::time::Duration;
use tokio::io::AsyncWriteExt;

#[derive(Clone, Copy)]
enum Case {
    Commit,
    StaleRevision,
    LostAck,
}

#[test]
fn f_uiobjectoverlay_live_door_commits_one_overlay_delta() -> TestResult {
    run(
        Case::Commit,
        "f_uiobjectoverlay_live_door_commits_one_overlay_delta",
    )
}

#[test]
fn f_uiobjectoverlay_stale_door_use_keeps_revision_on_reconnect() -> TestResult {
    run(
        Case::StaleRevision,
        "f_uiobjectoverlay_stale_door_use_keeps_revision_on_reconnect",
    )
}

#[test]
fn f_uiobjectoverlay_lost_door_ack_replays_without_a_second_transition() -> TestResult {
    run(
        Case::LostAck,
        "f_uiobjectoverlay_lost_door_ack_replays_without_a_second_transition",
    )
}

fn run(case: Case, name: &'static str) -> TestResult {
    run_async(async move |admin| {
        let h = Harness::create_with_admission_seed(admin, "uiobjectoverlay_door", false, false)
            .await?;
        let recovery = RecoverySource::start(&h).await?;
        prepare_owned_session(&h).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let world = fence(1)?.runtime_scope.world_id();
        let room = crate::content::qualify_native_entry_room(world).map_err(debug)?;
        let start = room.entry_start();
        let pin = ChannelContentPin::from_activation(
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
        owner
            .runtime
            .lock()
            .await
            .initialize_first_entry_position(deps.actor)
            .map_err(debug)?;
        let mut admitted = deps.admitted;
        admitted.first_entry = FirstEntryOutcome::Positioned;
        let sessions = FreshAdmissionStore::from_root(h.root.clone());
        let current = sessions.current_session(admitted.game_session_id).await?;
        assert_eq!(
            current.current_connection_generation().get(),
            admitted.continuity.connection_generation
        );
        admitted.item_fence = crate::gameplay_transport::item_fence_of(current);
        owner.states.command_ingress.admit(admitted.game_session_id);

        let before = owner
            .observe_world_object_overlay()
            .await
            .ok_or("initial door")?;
        assert_eq!(before.state, b"oteryn:reference.state.closed");
        let mut opened = before.clone();
        opened.state = b"oteryn:reference.state.open".to_vec();
        opened.revision += 1;
        let request_id = admitted.continuity.next_command_id;
        let generation = admitted.continuity.connection_generation;
        let request = use_frame(generation, request_id, &before)?;
        let (mut server, mut client) = tokio::io::duplex(1 << 20);
        let owner = &owner;
        let drive = async move {
            let seen = read_snapshot(&mut client).await?;
            assert_eq!(seen, vec![(before.revision, vec![before.clone()])]);
            write_frame(&mut client, &request).await?;
            if matches!(case, Case::LostAck) {
                // Wait for the commit through the owner while leaving the command reply unread.
                loop {
                    if owner.observe_world_object_overlay().await.as_ref() == Some(&opened) {
                        break;
                    }
                    tokio::task::yield_now().await;
                }
            } else {
                read_use(
                    &mut client,
                    request_id,
                    CommandStatus::Accepted,
                    UseDisposition::Committed,
                    Some(&opened),
                )
                .await?;
                if matches!(case, Case::StaleRevision) {
                    let stale = use_frame(generation, request_id + 1, &before)?;
                    write_frame(&mut client, &stale).await?;
                    read_use(
                        &mut client,
                        request_id + 1,
                        CommandStatus::Accepted,
                        UseDisposition::StaleState,
                        None,
                    )
                    .await?;
                }
            }
            client.shutdown().await?;
            if matches!(case, Case::LostAck) {
                // Discard transport bytes without applying the command acknowledgement or delta.
                tokio::io::copy(&mut client, &mut tokio::io::sink()).await?;
            } else {
                drain_without_overlay(&mut client).await?;
            }
            Ok::<_, Box<dyn std::error::Error>>((before, opened))
        };
        let serve = async {
            let end = Box::pin(serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS)).await;
            drop(server);
            end
        };
        let (end, expected) = tokio::time::timeout(Duration::from_secs(20), async {
            tokio::join!(serve, drive)
        })
        .await?;
        let (before, opened) = expected?;
        let ConnectionEnd::AdmittedThenDisconnected(lost) = end else {
            return Err(format!("unexpected first connection end: {end:?}").into());
        };
        assert_eq!(lost.continuity.overlay_revision, opened.revision);
        assert_eq!(
            owner.observe_world_object_overlay().await,
            Some(opened.clone())
        );

        if !matches!(case, Case::Commit) {
            assert_eq!(
                owner.lose_control(lost, Duration::ZERO, None).await,
                ControlLossResult::Recorded
            );
            let token = RecoverySource::token(2)?;
            let resumed = owner
                .resume(ResumeAttempt {
                    game_session_id: lost.game_session_id,
                    recovery_material: token.as_bytes(),
                    transport: AuthenticatedTransportRefV1::decode(&[2; 16]).map_err(debug)?,
                    last_applied_server_sequence: if matches!(case, Case::LostAck) {
                        admitted.continuity.server_sequence
                    } else {
                        lost.continuity.server_sequence
                    },
                    supported_capabilities: &[],
                })
                .await
                .map_err(debug)?;
            assert_eq!(resumed.continuity.connection_generation, generation + 1);
            assert_eq!(
                sessions
                    .current_session(resumed.game_session_id)
                    .await?
                    .current_connection_generation()
                    .get(),
                generation + 1
            );
            let (mut server, mut client) = tokio::io::duplex(1 << 20);
            let drive = async {
                assert_eq!(
                    read_snapshot(&mut client).await?,
                    vec![(opened.revision, vec![opened.clone()])]
                );
                if matches!(case, Case::LostAck) {
                    let replay = use_frame(generation + 1, request_id, &before)?;
                    write_frame(&mut client, &replay).await?;
                    read_use(
                        &mut client,
                        request_id,
                        CommandStatus::DuplicateReplay,
                        UseDisposition::Committed,
                        None,
                    )
                    .await?;
                    // A stale generation's next command would otherwise be able to close the door.
                    let stale = use_frame(generation, resumed.continuity.next_command_id, &opened)?;
                    write_frame(&mut client, &stale).await?;
                }
                client.shutdown().await?;
                drain_without_overlay(&mut client).await
            };
            let serve = async {
                let end =
                    Box::pin(serve_admitted(&mut server, resumed, owner, IDLE_LIVENESS)).await;
                drop(server);
                end
            };
            let (end, drove) = tokio::time::timeout(Duration::from_secs(20), async {
                tokio::join!(serve, drive)
            })
            .await?;
            drove?;
            if matches!(case, Case::LostAck) {
                assert!(
                    matches!(
                        end,
                        ConnectionEnd::AdmittedThenClosed(
                            _,
                            FoundationProtocolError::StaleConnectionGeneration
                        )
                    ),
                    "{end:?}"
                );
            }
            assert_eq!(owner.observe_world_object_overlay().await, Some(opened));
        }
        drop(authority);
        drop(seal);
        h.cleanup().await?;
        eprintln!("POSTGRES_CASE_COMPLETED {name}");
        Ok(())
    })
}

fn use_frame(
    generation: u64,
    command_id: u64,
    entry: &WorldObjectOverlayEntry,
) -> TestResult<Vec<u8>> {
    let payload = encode_use_intent(&WorldObjectTarget {
        placement: entry.placement.clone(),
        expected_revision: entry.revision,
    })
    .map_err(debug)?;
    Ok(encode_client_command(
        generation,
        &ClientCommandValue {
            command_id,
            command_type: COMMAND_TYPE_USE_INTENT,
            payload: &payload,
        },
    )
    .map_err(debug)?)
}

async fn read_snapshot(
    client: &mut tokio::io::DuplexStream,
) -> TestResult<Vec<(u64, Vec<WorldObjectOverlayEntry>)>> {
    let mut overlay = Vec::new();
    loop {
        let bytes = read_frame(client).await?;
        let envelope = decode_wire_envelope(&bytes).map_err(debug)?;
        match envelope.message_type() {
            MessageType::SnapshotChunk => {
                let (_, domains) = decode_snapshot_chunk(envelope.payload()).map_err(debug)?;
                for domain in domains
                    .into_iter()
                    .filter(|domain| domain.domain_id == STATE_DOMAIN_WORLD_OBJECT_OVERLAY)
                {
                    overlay.push((
                        domain.revision,
                        decode_world_object_overlay_snapshot(domain.payload).map_err(debug)?,
                    ));
                }
            }
            MessageType::SnapshotCommit => return Ok(overlay),
            _ => {}
        }
    }
}

async fn read_use(
    client: &mut tokio::io::DuplexStream,
    id: u64,
    status: CommandStatus,
    disposition: UseDisposition,
    entry: Option<&WorldObjectOverlayEntry>,
) -> TestResult {
    let mut saw_result = false;
    loop {
        let bytes = read_frame(client).await?;
        let envelope = decode_wire_envelope(&bytes).map_err(debug)?;
        match envelope.message_type() {
            MessageType::CommandResult => {
                let result = decode_command_result(envelope.payload()).map_err(debug)?;
                assert!(!saw_result);
                assert_eq!((result.command_id, result.status), (id, status));
                assert_eq!(
                    decode_use_result(result.payload).map_err(debug)?,
                    disposition
                );
                saw_result = true;
                if entry.is_none() {
                    return Ok(());
                }
            }
            MessageType::StateDelta => {
                let delta = decode_state_delta(envelope.payload()).map_err(debug)?;
                if delta.domain_id == STATE_DOMAIN_WORLD_OBJECT_OVERLAY {
                    eprintln!("UIOBJECT_CAPTURE_OVERLAY {:02x?}", delta.payload);
                    let entry = entry.ok_or("unexpected overlay delta")?;
                    assert!(saw_result);
                    assert_eq!(
                        (delta.base_revision, delta.new_revision),
                        (entry.revision - 1, entry.revision)
                    );
                    assert_eq!(
                        decode_world_object_overlay_delta(delta.payload).map_err(debug)?,
                        *entry
                    );
                    return Ok(());
                }
            }
            _ => {}
        }
    }
}

async fn drain_without_overlay(client: &mut tokio::io::DuplexStream) -> TestResult {
    loop {
        let bytes = match read_frame(client).await {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == std::io::ErrorKind::UnexpectedEof => return Ok(()),
            Err(error) => return Err(error.into()),
        };
        let envelope = decode_wire_envelope(&bytes).map_err(debug)?;
        if envelope.message_type() == MessageType::StateDelta {
            let delta = decode_state_delta(envelope.payload()).map_err(debug)?;
            assert_ne!(delta.domain_id, STATE_DOMAIN_WORLD_OBJECT_OVERLAY);
        }
    }
}

#[test]
fn f_uiobjectoverlay_bundle_use_replaces_only_the_door_tile() -> TestResult {
    use crate::foundation::MovementLocalPosition;
    use crate::gameplay_transport::bundle_map_position::bundle_world_map;
    use crate::gameplay_transport::connection::UseCommand;
    use crate::gameplay_transport::item_view::SessionItemView;
    use crate::gameplay_transport::world_map::{MapUpdate, SessionMapView};
    use crate::map::boot::tests::{DOOR_AT, door_items, door_key, door_world};
    use oteryn_protocol_oteryn::world_map::{
        MapDefinition, MapOrigin, MapTile, STATE_DOMAIN_WORLD_MAP_VIEW, decode_world_map_delta,
        decode_world_map_snapshot,
    };

    run_async(async |admin| {
        let h =
            Harness::create_with_admission_seed(admin, "uiobjectoverlay_map", true, false).await?;
        super::prepare_current_session(&h).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let deps = Dependencies::new()?;
        let world = door_world()?;
        let cells = world
            .movement_cells(deps.room.movement_cells())
            .map_err(debug)?;
        let mut owner = deps.owner(&h, &authority);
        owner.movement_cells = (&cells).into();
        let mut view = SessionMapView::default();
        let mut items = SessionItemView::resume(deps.admitted.continuity.item_view);
        let snapshot = {
            let mut runtime = owner.runtime.lock().await;
            runtime
                .initialize_pinned_test_position(
                    deps.actor,
                    MovementLocalPosition {
                        x: i32::from(DOOR_AT.x) - 1,
                        y: i32::from(DOOR_AT.y),
                        floor: -i16::from(DOOR_AT.floor),
                    },
                )
                .map_err(debug)?;
            bundle_world_map(&mut runtime, &cells, deps.actor, &mut view, &mut items)
                .ok_or("map owner")?
                .map_err(debug)?
        };
        let Some(MapUpdate::Snapshot(snapshot)) = snapshot else {
            return Err("missing door map snapshot".into());
        };
        let before = decode_world_map_snapshot(&snapshot.payload).map_err(debug)?;
        let door_at = oteryn_protocol_oteryn::world_spatial::ActorPosition {
            x: i32::from(DOOR_AT.x),
            y: i32::from(DOOR_AT.y),
            floor: -i16::from(DOOR_AT.floor),
        };
        let before_tile = before
            .tiles
            .iter()
            .find(|tile| tile.position == door_at)
            .ok_or("door tile")?;
        let door_item = |tile: &MapTile| {
            tile.items
                .iter()
                .find(|item| matches!(item.origin, MapOrigin::BaseOrdinal { ordinal: 1, .. }))
                .copied()
        };
        let closed = door_item(before_tile).ok_or("closed door item")?;
        assert_eq!(
            closed.origin,
            MapOrigin::BaseOrdinal {
                ordinal: 1,
                object_revision: 0
            }
        );
        assert_eq!(
            closed.definition,
            MapDefinition::Item(
                door_items("oteryn:item.tibia.i1629")
                    .ok_or("fixture closed definition")?
                    .reference
            )
        );

        let mut placement = world.base().digest().to_vec();
        placement.extend_from_slice(&door_key().to_be_bytes());
        let outcome = owner
            .use_object(
                deps.actor,
                UseCommand {
                    game_session_id: deps.admitted.game_session_id,
                    command_id: 1,
                    item_fence: None,
                },
                WorldObjectTarget {
                    placement,
                    expected_revision: 0,
                },
            )
            .await;
        assert_eq!(outcome.disposition, UseDisposition::Committed);
        assert_eq!(outcome.committed, None);

        let update = {
            let mut runtime = owner.runtime.lock().await;
            bundle_world_map(&mut runtime, &cells, deps.actor, &mut view, &mut items)
                .ok_or("map owner")?
                .map_err(debug)?
        };
        let Some(MapUpdate::Delta(delta)) = update else {
            return Err("no map delta after committed door USE".into());
        };
        assert_eq!(
            (delta.domain_id, delta.from, delta.to),
            (
                STATE_DOMAIN_WORLD_MAP_VIEW,
                snapshot.revision,
                snapshot.revision + 1
            )
        );
        let changed = decode_world_map_delta(&before.header, &delta.payload).map_err(debug)?;
        assert!(changed.cleared.is_empty());
        assert_eq!(changed.tiles.len(), 1);
        assert_eq!(changed.tiles[0].position, door_at);
        let opened = door_item(&changed.tiles[0]).ok_or("open door item")?;
        assert_eq!(
            opened.origin,
            MapOrigin::BaseOrdinal {
                ordinal: 1,
                object_revision: 1
            }
        );
        assert_eq!(
            opened.definition,
            MapDefinition::Item(
                door_items("oteryn:item.tibia.i1630")
                    .ok_or("fixture open definition")?
                    .reference
            )
        );
        eprintln!("UIOBJECT_CAPTURE_MAP_BEFORE {:02x?}", snapshot.payload);
        eprintln!("UIOBJECT_CAPTURE_MAP_DELTA {:02x?}", delta.payload);
        drop(owner);
        drop(authority);
        drop(seal);
        h.cleanup().await?;
        eprintln!(
            "POSTGRES_CASE_COMPLETED f_uiobjectoverlay_bundle_use_replaces_only_the_door_tile"
        );
        Ok(())
    })
}
