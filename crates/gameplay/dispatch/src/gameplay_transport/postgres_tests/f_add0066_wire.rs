use super::autowalk_fixtures::{COIN, DOOR, at, bundle, object, place, pos, read, result, send};
use super::fixture::{Harness, debug, id, join_two, run};
use super::house_transfer_fixtures::{RecoverySource, prepare_owned_session, resume_same_session};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::content::channel_content_pin::ChannelContentPin;
use crate::foundation::ChannelRuntimeV1;
use crate::gameplay_transport::ComposedFreshAdmission;
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::{
    AdmittedSession, ConnectionEnd, ControlLossResult, FirstEntryOutcome, FreshAdmissionAuthority,
    IDLE_LIVENESS, serve_admitted,
};
use crate::map::boot::{BootPins, boot};
use crate::map::facts::ItemDefinition;
use oteryn_protocol_oteryn::item_view::{
    ItemHandle, ItemMoveDestination, ItemMoveIntent, ItemMoveSelection, encode_item_move_intent_for,
};
use oteryn_protocol_oteryn::world_object::encode_use_intent;
use oteryn_protocol_oteryn::world_spatial::{StepDirection, encode_step_intent};
use oteryn_protocol_oteryn::{
    ClientCommandValue, CommandStatus, MessageType, decode_command_result, decode_wire_envelope,
    encode_client_command,
};
use std::time::Duration;
use tokio::io::{AsyncWriteExt, DuplexStream};

#[test]
fn blocked_step_locked_use_and_stale_move_get_exact_trailers_only_when_selected() -> TestResult {
    on_connection_stack(Scenario::Wire)
}

#[test]
fn lost_blocked_step_reply_replays_the_detail_on_the_new_generation_without_moving() -> TestResult {
    on_connection_stack(Scenario::Reconnect)
}

#[test]
fn paced_step_refusal_keeps_its_wire_payload_with_or_without_detail() -> TestResult {
    on_connection_stack(Scenario::Pacing)
}

#[test]
fn overweight_pickup_reports_capacity_without_moving_the_item() -> TestResult {
    on_connection_stack(Scenario::Capacity)
}

#[derive(Clone, Copy)]
enum Scenario {
    Wire,
    Reconnect,
    Pacing,
    Capacity,
}

fn on_connection_stack(case: Scenario) -> TestResult {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || scenario(case).map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "ADD-0066 dispatch thread panicked")?
        .map_err(Into::into)
}

fn with_locked_doors(
    bytes: &[u8],
    mut pins: crate::map::BundlePins,
) -> TestResult<(Vec<u8>, crate::map::BundlePins)> {
    let mut map = oteryn_world_bundle::bundle::read(bytes).map_err(debug)?;
    let tiles = &mut map.sectors[0].tiles;
    let distant = tiles
        .iter_mut()
        .find(|tile| (tile.x, tile.y) == (12, 1))
        .and_then(|tile| tile.items.last_mut())
        .ok_or("distant door")?;
    distant.attrs.action = Some(101);
    let adjacent = distant.clone();
    for xy in [(2, 2), (2, 4)] {
        tiles
            .iter_mut()
            .find(|tile| (tile.x, tile.y) == xy)
            .ok_or("adjacent tile")?
            .items
            .push(adjacent.clone());
    }
    let bytes = oteryn_world_bundle::writer::write(&map.manifest, &map.sectors, &map.spawns)
        .map_err(debug)?;
    pins.digest = oteryn_world_bundle::bundle::read(&bytes)
        .map_err(debug)?
        .digest;
    Ok((bytes, pins))
}

fn scenario(case: Scenario) -> TestResult {
    run(async move |admin| {
        let h = Harness::create_with_admission_seed(
            admin,
            match case {
                Scenario::Wire => "f66_wire",
                Scenario::Reconnect => "f66_resume",
                Scenario::Pacing => "f66_pacing",
                Scenario::Capacity => "f66_capacity",
            },
            true,
            false,
        )
        .await?;
        let recovery = if matches!(case, Scenario::Reconnect) {
            let recovery = RecoverySource::start(&h).await?;
            prepare_owned_session(&h).await?;
            Some(recovery)
        } else {
            prepare_current_session(&h).await?;
            None
        };
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let mut deps = Dependencies::new()?;
        let (controller, pin) =
            super::death_ml_loss_composed_fixtures::production_generation_with_pin(
                deps.admitted.world_id,
                "content-1",
            )?;
        let active = controller.active().ok_or("active")?;
        deps.room = pin.qualified_room().clone();
        let native = active.native_gameplay().ok_or("native")?;
        let index = native.item_index().ok_or("item index")?;
        let reference = |key: &str| {
            index
                .definition_ref("Item", key, "definition-r1")
                .ok_or("item ref")
        };
        let (bytes, pins) = bundle(reference(DOOR)?.get() - 1, reference(COIN)?.get() - 1)?;
        let (bytes, pins) = with_locked_doors(&bytes, pins)?;
        let base = crate::map::load(&bytes, &pins).map_err(debug)?;
        let world = boot(
            &bytes,
            &BootPins {
                map_revision: crate::map::overlay::map_revision(&base),
                bundle: pins,
                start: pos(1, 1),
            },
            deps.admitted.world_id,
            deps.admitted.channel_id,
            |key| {
                Some(ItemDefinition {
                    reference: reference(key).ok()?,
                    solid: Some(key == DOOR),
                    blocks_projectile: key == DOOR,
                    pickupable: key == COIN,
                    door: key == DOOR,
                })
            },
        )
        .map_err(debug)?;
        let cells = world
            .movement_cells(deps.room.movement_cells())
            .map_err(debug)?;
        let channel_pin = ChannelContentPin::from_activation(
            deps.admitted.world_id,
            1,
            active.identity().server_artifact_digest(),
            active.identity().client_artifact_digest(),
            pin.frame_binding().digest(),
            world.map_revision_digest(),
            (1, 1, 7),
        );
        let mut runtime = ChannelRuntimeV1::from_committed_assignment(
            deps.admitted.world_id,
            deps.admitted.channel_id,
            crate::foundation::NodeId::decode(&id(1)).map_err(debug)?,
            1,
            1,
            1,
            "runtime-scope-assignment:1",
            2,
            channel_pin,
        )
        .map_err(debug)?;
        let reservation = runtime
            .reserve_fresh_session(deps.admitted.game_session_id)
            .map_err(debug)?;
        deps.actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
        runtime
            .initialize_pinned_test_position(deps.actor, at(1, 1))
            .map_err(debug)?;
        deps.runtime = tokio::sync::Mutex::new(runtime);
        let mut owner = deps.owner(&h, &authority);
        if let Some(recovery) = &recovery {
            owner.evidence = &recovery.evidence;
        }
        owner.active_generation = Some(active);
        owner.test_step_wait_receipts = Some(false);
        owner.movement_cells = (&cells).into();
        let current =
            crate::durability::fresh_admission::FreshAdmissionStore::from_root(h.root.clone())
                .current_session_at(deps.admitted.game_session_id)
                .await?
                .0;
        let fence = crate::gameplay_transport::item_fence_of(current).ok_or("item fence")?;
        sqlx::query("INSERT INTO game_control_scope_grants VALUES (session_user, encode($1,'hex')::uuid, encode($2,'hex')::uuid, 4)")
            .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
        sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid, encode($2,'hex')::uuid, 1, NULL, $3, $4, $5)")
            .bind(id(42).as_slice()).bind(id(43).as_slice()).bind(active.identity().server_artifact_digest().as_slice())
            .bind(active.identity().client_artifact_digest().as_slice()).bind(pin.frame_binding().digest().as_slice()).execute(&h.pool).await?;
        let mut admitted = deps.admitted;
        admitted.runtime_actor = Some(deps.actor);
        admitted.first_entry = FirstEntryOutcome::Positioned;
        admitted.item_fence = Some(fence);
        deps.runtime
            .lock()
            .await
            .bind_attacker_lease(
                deps.actor,
                admitted.game_session_id,
                current.current_character_lease(),
            )
            .map_err(debug)?;
        let fresh = super::fresh_fixture::fresh::Source::new(0)?.request()?;
        h.root
            .initialize_admission_equipment(
                &authority,
                &h.node,
                &fence,
                active.identity().server_artifact_digest(),
                fresh.operation(),
            )
            .await
            .map_err(debug)?;
        let digest = world.base().digest();
        deps.initialize(&owner).await;
        let negotiated = &[4, 6, 11, 15, 18, 31, 66];
        let completed = match case {
            Scenario::Pacing => {
                place(&owner, admitted, at(2, 1)).await?;
                for (requested, blocked) in [
                    (&[4, 6, 11, 13, 15, 18, 31, 66][..], &[8, 2, 120, 1][..]),
                    (&[4, 6, 11, 13, 15, 18, 31][..], &[8, 2][..]),
                ] {
                    admit_selection(&owner, &mut admitted, requested)?;
                    admitted = check_pacing(&owner, admitted, blocked).await?;
                }
                "paced_step_refusal_keeps_its_wire_payload_with_or_without_detail"
            }
            Scenario::Capacity => {
                super::item_look_fixtures::seed_main_backpack(
                    &h,
                    &[("oteryn:item.tibia.i3277", 100); 8],
                )
                .await?;
                place(&owner, admitted, at(1, 4)).await?;
                let before = super::full_world_support::ledger(&h).await?;
                for (requested, expected) in [
                    (negotiated.as_slice(), &[8, 9, 120, 4][..]),
                    (&[4, 6, 11, 15, 18, 31][..], &[8, 9][..]),
                ] {
                    admit_selection(&owner, &mut admitted, requested)?;
                    admitted = check_capacity(&owner, admitted, expected).await?;
                    assert_eq!(super::full_world_support::ledger(&h).await?, before);
                }
                admit_selection(&owner, &mut admitted, negotiated)?;
                native_feedback(&owner, admitted, digest).await?;
                assert_eq!(super::full_world_support::ledger(&h).await?, before);
                "overweight_pickup_reports_capacity_without_moving_the_item"
            }
            Scenario::Reconnect => {
                admit_selection(&owner, &mut admitted, negotiated)?;
                place(&owner, admitted, at(2, 1)).await?;
                let before = super::full_world_support::ledger(&h).await?;
                lost_refusal(&owner, admitted).await?;
                assert_eq!(super::full_world_support::ledger(&h).await?, before);
                "lost_blocked_step_reply_replays_the_detail_on_the_new_generation_without_moving"
            }
            Scenario::Wire => {
                for requested in [negotiated.as_slice(), &[4, 6, 11, 15, 18, 31][..]] {
                    admit_selection(&owner, &mut admitted, requested)?;
                    place(&owner, admitted, at(2, 1)).await?;
                    admitted = check_refusals(&owner, admitted, digest).await?;
                }
                for door in [pos(2, 2), pos(12, 1)] {
                    let key = crate::map::view::placement_key(door, 1).ok_or("door placement")?;
                    assert_eq!(world.facts().doors().revision(key), 0);
                }
                "blocked_step_locked_use_and_stale_move_get_exact_trailers_only_when_selected"
            }
        };
        drop(owner);
        drop(authority);
        drop(seal);
        h.cleanup().await?;
        eprintln!("POSTGRES_CASE_COMPLETED {completed}");
        Ok(())
    })
}

fn admit_selection(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    capabilities: &[u32],
) -> TestResult {
    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(owner.offered_capabilities(), capabilities)
            .ok_or("selection")?;
    assert_eq!(
        admitted.continuity.selected_capabilities.as_slice(),
        capabilities
    );
    Ok(())
}

async fn check_refusals(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    digest: [u8; 32],
) -> TestResult<AdmittedSession> {
    let detail = admitted.continuity.selected_capabilities.contains(66);
    let stale_move = encode_item_move_intent_for(
        &ItemMoveIntent {
            source: ItemHandle::MAX,
            destination: ItemMoveDestination::MainBackpack,
        },
        ItemMoveSelection::default(),
    )
    .map_err(debug)?;
    let use_at = |x, y, revision| -> TestResult<Vec<u8>> {
        encode_use_intent(&object(digest, pos(x, y), revision)?)
            .map_err(|error| debug(error).into())
    };
    let cases = [
        ("invalid STEP", 1, vec![8, 127], &[8, 3][..], &[][..]),
        (
            "blocked STEP",
            1,
            encode_step_intent(StepDirection::East),
            &[8, 2],
            &[120, 1],
        ),
        ("invalid MOVE", 9, vec![8, 0], &[8, 9], &[120, 1]),
        ("stale MOVE", 9, stale_move, &[8, 2], &[120, 1]),
        ("invalid USE", 2, vec![0], &[8, 6], &[120, 1]),
        ("stale USE", 2, use_at(2, 2, 99)?, &[8, 4], &[]),
        // Crystal 201189f8 data/scripts/actions/doors/key_door.lua:29-34.
        // https://tibia.fandom.com/wiki/Door describes the retail key lock.
        ("locked USE", 2, use_at(2, 2, 0)?, &[8, 11], &[120, 8]),
        // Crystal 201189f8 src/game/game.cpp:4219-4243 checks range and path before
        // the key-door script. Oteryn reports TooFar for the blocked route.
        (
            "distant locked USE",
            2,
            use_at(12, 1, 0)?,
            &[8, 5],
            &[120, 2],
        ),
    ];
    let success_id = admitted.continuity.next_command_id + u64::try_from(cases.len())?;
    let (mut server, mut peer) = tokio::io::duplex(1 << 20);
    let flow = async {
        read_join(&mut peer).await?;
        for (offset, (label, command, intent, legacy, trailer)) in cases.into_iter().enumerate() {
            let id = admitted.continuity.next_command_id + u64::try_from(offset)?;
            if command == 2 {
                super::m44_source_lifecycle_fixtures::wait_for_world_action(owner, &admitted)
                    .await?;
            }
            send(&mut peer, id, command, &intent).await?;
            let (payload, steps) = result(&mut peer, id).await?;
            let expected = if detail {
                [legacy, trailer].concat()
            } else {
                legacy.to_vec()
            };
            assert_eq!(
                payload, expected,
                "{label}, capability 66 selected: {detail}"
            );
            assert_eq!(steps, 0, "{label}");
        }
        send(
            &mut peer,
            success_id,
            1,
            &encode_step_intent(StepDirection::West),
        )
        .await?;
        let (payload, _) = result(&mut peer, success_id).await?;
        assert_eq!(payload, &[8, 1], "successful STEP carries no detail");
        peer.shutdown().await?;
        Ok::<_, Box<dyn std::error::Error>>(())
    };
    let (end, outcome) = join_two(serve(&mut server, admitted, owner), flow).await;
    outcome?;
    let ended = disconnected(end)?;
    assert_position(owner, ended, at(1, 1)).await?;
    Ok(ended)
}

async fn lost_refusal(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult {
    let id = admitted.continuity.next_command_id;
    let generation = admitted.continuity.connection_generation;
    let (mut server, mut proxy) = tokio::io::duplex(1 << 20);
    let proxy_flow = async {
        read_join(&mut proxy).await?;
        send(&mut proxy, id, 1, &encode_step_intent(StepDirection::East)).await?;
        // The proxy receives the server reply and drops it before delivery to the client.
        let lost = read_refused_result(&mut proxy).await?;
        proxy.shutdown().await?;
        Ok::<_, Box<dyn std::error::Error>>(lost)
    };
    let (end, lost) = join_two(serve(&mut server, admitted, owner), proxy_flow).await;
    let lost = lost?;
    let envelope = decode_wire_envelope(&lost)?;
    let lost = decode_command_result(envelope.payload())?;
    assert_eq!(envelope.connection_generation(), generation);
    assert_eq!(
        (lost.command_id, lost.status, lost.payload),
        (id, CommandStatus::Accepted, &[8, 2, 120, 1][..])
    );
    let ended = disconnected(end)?;
    assert_position(owner, ended, at(2, 1)).await?;
    assert_eq!(
        owner.lose_control(ended, Duration::ZERO, None).await,
        ControlLossResult::Recorded
    );
    let resumed = resume_same_session(
        owner,
        ended.game_session_id,
        &RecoverySource::token(7)?,
        10,
        ended.continuity.selected_capabilities.as_slice(),
    )
    .await?;
    assert_eq!(resumed.continuity.connection_generation, generation + 1);
    assert_eq!(resumed.continuity.next_command_id, id + 1);
    // The same intent could now move east if executed again.
    place(owner, resumed, at(1, 1)).await?;

    let (mut server, mut peer) = tokio::io::duplex(1 << 20);
    let retry_flow = async {
        read_join(&mut peer).await?;
        let retry = encode_client_command(
            generation + 1,
            &ClientCommandValue {
                command_id: id,
                command_type: 1,
                payload: &encode_step_intent(StepDirection::East),
            },
        )?;
        peer.write_u32(u32::try_from(retry.len())?).await?;
        peer.write_all(&retry).await?;
        let frame = read_refused_result(&mut peer).await?;
        let envelope = decode_wire_envelope(&frame)?;
        let reply = decode_command_result(envelope.payload())?;
        assert_eq!(envelope.connection_generation(), generation + 1);
        assert_eq!(
            (reply.command_id, reply.status, reply.payload),
            (id, CommandStatus::DuplicateReplay, lost.payload)
        );
        peer.shutdown().await?;
        Ok::<_, Box<dyn std::error::Error>>(())
    };
    let (end, retried) = join_two(serve(&mut server, resumed, owner), retry_flow).await;
    retried?;
    let ended = disconnected(end)?;
    assert_eq!(ended.continuity.next_command_id, id + 1);
    assert_position(owner, ended, at(1, 1)).await
}

fn disconnected(end: ConnectionEnd) -> TestResult<AdmittedSession> {
    match end {
        ConnectionEnd::AdmittedThenDisconnected(admitted) => Ok(admitted),
        other => Err(format!("{other:?}").into()),
    }
}

async fn assert_position(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    expected: crate::foundation::MovementLocalPosition,
) -> TestResult {
    let actor = admitted.runtime_actor.ok_or("actor")?;
    assert_eq!(
        owner
            .runtime
            .lock()
            .await
            .read_actor_position(actor)
            .map_err(debug)?
            .position(),
        expected
    );
    Ok(())
}

async fn read_join(peer: &mut DuplexStream) -> TestResult {
    loop {
        let frame = read(peer).await?;
        if decode_wire_envelope(&frame)?.message_type() == MessageType::SnapshotCommit {
            return Ok(());
        }
    }
}

async fn read_refused_result(peer: &mut DuplexStream) -> TestResult<Vec<u8>> {
    loop {
        let frame = read(peer).await?;
        let envelope = decode_wire_envelope(&frame)?;
        match envelope.message_type() {
            MessageType::CommandResult => return Ok(frame),
            MessageType::StateDelta => assert_ne!(
                oteryn_protocol_oteryn::decode_state_delta(envelope.payload())?.domain_id,
                1
            ),
            MessageType::ProtocolError => return Err("unexpected protocol error".into()),
            _ => {}
        }
    }
}

async fn check_pacing(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    blocked: &[u8],
) -> TestResult<AdmittedSession> {
    let actor = admitted.runtime_actor.ok_or("actor")?;
    let id = admitted.continuity.next_command_id;
    let (mut server, mut peer) = tokio::io::duplex(1 << 20);
    let flow = async {
        read_join(&mut peer).await?;
        let holder = std::sync::Arc::new(());
        assert_eq!(owner.begin_actor_step(actor, &holder).await, None);
        let due = tokio::time::Instant::now() + Duration::from_secs(3);
        owner
            .record_actor_step_deadline(actor, &holder, Some(due))
            .await;
        let east = encode_step_intent(StepDirection::East);
        send(&mut peer, id, 1, &east).await?;
        send(&mut peer, id + 1, 1, &east).await?;
        for (command, status, payload) in [
            (id, CommandStatus::Accepted, blocked),
            (id + 1, CommandStatus::Rejected, &[8, 4][..]),
        ] {
            let frame = read_refused_result(&mut peer).await?;
            let envelope = decode_wire_envelope(&frame)?;
            let reply = decode_command_result(envelope.payload())?;
            assert_eq!(
                (reply.command_id, reply.status, reply.payload),
                (command, status, payload)
            );
        }
        assert!(tokio::time::Instant::now() >= due);
        peer.shutdown().await?;
        Ok::<_, Box<dyn std::error::Error>>(())
    };
    let (end, outcome) = join_two(serve(&mut server, admitted, owner), flow).await;
    outcome?;
    let ended = disconnected(end)?;
    assert_position(owner, ended, at(2, 1)).await?;
    Ok(ended)
}

async fn check_capacity(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    expected: &[u8],
) -> TestResult<AdmittedSession> {
    use oteryn_protocol_oteryn::world_map::{
        MapOrigin, STATE_DOMAIN_WORLD_MAP_VIEW, decode_world_map_snapshot,
    };
    let id = admitted.continuity.next_command_id;
    let (mut server, mut peer) = tokio::io::duplex(1 << 20);
    let flow = async {
        let mut coin = None;
        loop {
            let frame = read(&mut peer).await?;
            let envelope = decode_wire_envelope(&frame)?;
            if envelope.message_type() == MessageType::SnapshotChunk {
                for domain in oteryn_protocol_oteryn::decode_snapshot_chunk(envelope.payload())?.1 {
                    if domain.domain_id != STATE_DOMAIN_WORLD_MAP_VIEW {
                        continue;
                    }
                    let map = decode_world_map_snapshot(domain.payload).map_err(debug)?;
                    coin = map
                        .tiles
                        .iter()
                        .find(|tile| (tile.position.x, tile.position.y) == (1, 5))
                        .and_then(|tile| {
                            tile.items.iter().find_map(|item| match item.origin {
                                MapOrigin::Handle(handle) => Some(handle),
                                _ => None,
                            })
                        });
                }
            }
            if envelope.message_type() == MessageType::SnapshotCommit {
                break;
            }
        }
        let payload = encode_item_move_intent_for(
            &ItemMoveIntent {
                source: coin.ok_or("coin still present at its map origin")?,
                destination: ItemMoveDestination::MainBackpack,
            },
            ItemMoveSelection::default(),
        )
        .map_err(debug)?;
        send(&mut peer, id, 9, &payload).await?;
        let frame = read_refused_result(&mut peer).await?;
        let envelope = decode_wire_envelope(&frame)?;
        let reply = decode_command_result(envelope.payload())?;
        // Crystal 201189f8 src/utils/tools.cpp:1429-1430, RETURNVALUE_NOTENOUGHCAPACITY.
        assert_eq!(
            (reply.command_id, reply.status, reply.payload),
            (id, CommandStatus::Accepted, expected)
        );
        peer.shutdown().await?;
        Ok::<_, Box<dyn std::error::Error>>(())
    };
    let (end, outcome) = join_two(serve(&mut server, admitted, owner), flow).await;
    outcome?;
    let ended = disconnected(end)?;
    assert_position(owner, ended, at(1, 4)).await?;
    Ok(ended)
}

// Use the native Session and the same USE/MOVE feedback adapters consumed by PlayView.
async fn native_feedback(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    digest: [u8; 32],
) -> TestResult {
    use oteryn_dev_client::client_runtime::{inventory, world_interaction as interaction};
    use oteryn_protocol_oteryn::world_map::MapOrigin;
    use oteryn_session::{Admission, Session, read_frame, write_frame};

    let caps = admitted.continuity.selected_capabilities.as_slice();
    let character = admitted.item_fence.ok_or("item fence")?.character_id;
    let (mut server, peer) = tokio::io::duplex(1 << 20);
    let dispatch = async {
        read_frame(&mut server).await?;
        let accepted = oteryn_protocol_oteryn::encode_server_accepted(
            &oteryn_protocol_oteryn::ServerAcceptedValue {
                game_session_id: admitted.game_session_id,
                world_id: admitted.world_id,
                channel_id: admitted.channel_id,
                connection_generation: admitted.continuity.connection_generation,
                current_server_sequence: admitted.continuity.server_sequence,
                next_command_id: admitted.continuity.next_command_id,
                schema_revision: 1,
                selected_capabilities: caps,
            },
        )?;
        write_frame(&mut server, &accepted).await?;
        Ok::<_, Box<dyn std::error::Error>>(serve(&mut server, admitted, owner).await)
    };
    let flow = async {
        let mut client = Session::admit(
            peer,
            Admission {
                appearance_items: None,
                schema_revision: 1,
                character_id: oteryn_protocol_oteryn::CharacterId::decode(character.as_bytes())?,
                admission_material: b"add0066",
                client_build_id: "dispatch-refusal-feedback",
                supported_capabilities: caps,
                deadline: Duration::from_secs(20),
            },
        )
        .await?;
        let before = client.world_spatial().actor_position;
        let step = client.step(StepDirection::East).await?;
        assert_eq!(step.disposition, oteryn_session::StepDisposition::Blocked);
        assert_eq!(
            client
                .last_refusal_detail()
                .map(|detail| detail.reference_message()),
            Some("Sorry, not possible.")
        );
        assert_eq!(client.world_spatial().actor_position, before);

        let map = client.world_map_snapshot().ok_or("map baseline")?;
        let door = map
            .tiles
            .iter()
            .find(|tile| (tile.position.x, tile.position.y) == (2, 4))
            .ok_or("adjacent door tile")?;
        let command = interaction::Command {
            action: interaction::Action::Use,
            target: interaction::Target::Object(object(digest, pos(2, 4), 0)?),
            selection: Some(interaction::Selection {
                position: door.position,
                binding: Some((
                    map.header.content_generation,
                    map.header.bundle_digest,
                    map.header.reset_epoch,
                )),
            }),
        };
        assert_eq!(
            interaction::send(&mut client, &command).await?,
            "It is locked."
        );

        let coin = map
            .tiles
            .iter()
            .find(|tile| (tile.position.x, tile.position.y) == (1, 5))
            .and_then(|tile| {
                tile.items.iter().find_map(|item| match item.origin {
                    MapOrigin::Handle(handle) => Some(handle),
                    _ => None,
                })
            })
            .ok_or("coin handle")?;
        let reply = inventory::send(
            &mut client,
            inventory::MoveRequest {
                source: coin,
                destination: ItemMoveDestination::MainBackpack,
                count: None,
            },
        )
        .await?;
        assert_eq!(
            inventory::feedback(reply),
            "This object is too heavy for you to carry."
        );
        assert_eq!(client.world_spatial().actor_position, before);

        let step = client.step(StepDirection::West).await?;
        assert_eq!(step.disposition, oteryn_session::StepDisposition::Moved);
        assert_eq!(client.last_refusal_detail(), None);
        assert_eq!(client.world_spatial().actor_position.x, before.x - 1);
        Ok::<_, Box<dyn std::error::Error>>(())
    };
    let (end, outcome) = join_two(dispatch, flow).await;
    outcome?;
    assert_position(owner, disconnected(end?)?, at(0, 4)).await
}

async fn serve(
    stream: &mut DuplexStream,
    admitted: AdmittedSession,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
) -> ConnectionEnd {
    crate::durability::DurabilityRoot::with_holder_owner(serve_admitted(
        stream,
        admitted,
        owner,
        IDLE_LIVENESS,
    ))
    .await
}
