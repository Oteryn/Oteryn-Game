use super::autowalk_fixtures::{COIN, at, object, place, pos, read};
use super::fixture::{Harness, debug, id, join_two};
use super::house_transfer_fixtures::{RecoverySource, prepare_owned_session, resume_same_session};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::foundation::{
    ChannelContentPin, ChannelRuntimeV1, ControlLossMark, FoundationProtocolError, GameSessionId,
    NodeId,
};
use crate::gameplay_transport::ComposedFreshAdmission;
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::{
    AdmittedSession, ConnectionEnd, ControlLossResult, FirstEntryOutcome, FreshAdmissionAuthority,
    IDLE_LIVENESS, UseCommand, serve_admitted,
};
use crate::gameplay_transport::item_view::{ItemViewContinuity, SessionItemView};
use crate::gameplay_transport::map_door::WORLD_ACTION_COOLDOWN;
use crate::gameplay_transport::world_map::{MapUpdate, SessionMapView};
use crate::map::boot::{
    BootPins, BundleMap, boot, native_item_definition, tests::bundle_with_item_ids,
};
use crate::map::facts::BundleFacts;
use crate::map::overlay::{ChannelOverlay, VolatileItem};
use crate::map::view::{MapFacts, placement_key};
use oteryn_protocol_oteryn::world_map::{MapOrigin, decode_world_map_snapshot};
use oteryn_protocol_oteryn::world_object::{
    COMMAND_TYPE_USE_INTENT, UseDisposition, WorldObjectTarget, decode_use_result,
    encode_use_intent,
};
use oteryn_protocol_oteryn::{
    ClientCommandValue, CommandStatus, MessageType, decode_command_result, decode_snapshot_chunk,
    decode_wire_envelope, encode_client_command,
};
use tokio::io::{AsyncWriteExt, DuplexStream};

#[test]
fn ordinary_door_families_toggle_exact_pose_and_refuse_occupied_close() -> TestResult {
    exercise(
        "ordinary_door_families_toggle_exact_pose_and_refuse_occupied_close",
        Case::Occupancy,
    )
}

#[test]
fn ordinary_door_rejects_exhausted_unknown_and_dead_use_without_toggling() -> TestResult {
    exercise(
        "ordinary_door_rejects_exhausted_unknown_and_dead_use_without_toggling",
        Case::Refusals,
    )
}

#[test]
fn ordinary_door_replays_lost_reply_after_resume_and_fences_the_old_generation() -> TestResult {
    exercise(
        "ordinary_door_replays_lost_reply_after_resume_and_fences_the_old_generation",
        Case::Resume,
    )
}

#[derive(Clone, Copy)]
enum Case {
    Occupancy,
    Refusals,
    Resume,
}

fn exercise(name: &'static str, case: Case) -> TestResult {
    if crate::bestiary_postgres_harness::configured_admin().is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run_async(async move |admin| {
        let harness = Harness::create_with_admission_seed(admin, "f_m05", true, false).await?;
        let recovery = if matches!(case, Case::Resume) {
            let source = RecoverySource::start(&harness).await?;
            prepare_owned_session(&harness).await?;
            Some(source)
        } else {
            prepare_current_session(&harness).await?;
            None
        };
        let seal = harness.recovery.seal_current().map_err(debug)?;
        let authority = harness
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;

        // Crystal 201189f8 data/libs/tables/doors.lua:9,86 and
        // data/scripts/actions/doors/custom_door.lua:13-29, key_door.lua:35-50.
        let families: &[(u16, u16)] = if recovery.is_some() {
            &[(1629, 1630)]
        } else {
            &[(1629, 1630), (1638, 1639)]
        };
        for &(closed, open) in families {
            let mut deps = Dependencies::new()?;
            let (controller, pin) =
                crate::content::native_gameplay::test_support::activated_with_loot_tables(
                    deps.admitted.world_id,
                    None,
                );
            let active = controller.active().ok_or("active content")?;
            let native = active.native_gameplay().ok_or("native content")?;
            let index = native.item_index().ok_or("item index")?;
            let closed_key = format!("oteryn:item.tibia.i{closed}");
            let reference = |key: &str| index.definition_ref("Item", key, "definition-r1");
            let closed_item_id = reference(&closed_key).ok_or("closed item")?.get() - 1;
            let coin_item_id = reference(COIN).ok_or("coin item")?.get() - 1;
            let (bytes, pins) =
                bundle_with_item_ids((&closed_key, closed_item_id), (COIN, coin_item_id));
            let base = crate::map::load(&bytes, &pins).map_err(debug)?;
            let door = pos(6, 0);
            let start = pos(7, 0);
            let item = |key: &str| native_item_definition(Some(native), key);
            let world = boot(
                &bytes,
                &BootPins {
                    map_revision: crate::map::overlay::map_revision(&base),
                    bundle: pins,
                    start,
                },
                deps.admitted.world_id,
                deps.admitted.channel_id,
                item,
            )
            .map_err(debug)?;
            let cells = world
                .movement_cells(pin.qualified_room().movement_cells())
                .map_err(debug)?;
            let content_pin = ChannelContentPin::from_activation(
                deps.admitted.world_id,
                pin.activation_sequence(),
                pin.identity().server_artifact_digest(),
                pin.identity().client_artifact_digest(),
                world.frame_binding_digest(deps.admitted.world_id),
                world.map_revision_digest(),
                (7, 0, 7),
            );
            let mut runtime = ChannelRuntimeV1::from_committed_assignment(
                deps.admitted.world_id,
                deps.admitted.channel_id,
                NodeId::decode(&id(1)).map_err(debug)?,
                1,
                1,
                1,
                "runtime-scope-assignment:1",
                2,
                content_pin,
            )
            .map_err(debug)?;
            let session = deps.admitted.game_session_id;
            let slot = runtime.reserve_fresh_session(session).map_err(debug)?;
            deps.actor = runtime.commit_fresh_session(slot).map_err(debug)?;
            runtime
                .initialize_pinned_test_position(deps.actor, at(7, 0))
                .map_err(debug)?;
            deps.runtime = tokio::sync::Mutex::new(runtime);
            let mut owner = deps.owner(&harness, &authority);
            owner.active_generation = Some(active);
            owner.movement_cells = (&cells).into();
            deps.initialize(&owner).await;
            let mut admitted = deps.admitted;
            admitted.runtime_actor = Some(deps.actor);
            let key = placement_key(door, 1).ok_or("door placement")?;
            let target = |revision| object(world.base().digest(), door, revision);
            let assert_pose = |appearance: u16, revision: u64, walkable: bool| -> TestResult {
                let entry = world
                    .facts()
                    .base_entry(door, 1, closed_item_id)
                    .ok_or("door appearance")?;
                assert_eq!(entry.appearance_id, appearance);
                assert_eq!(world.facts().object_revision(key), revision);
                assert_eq!(world.enterable(door), walkable);
                assert_eq!(entry.blocks_projectile, !walkable);
                assert_eq!(
                    cells.index().lookup(
                        cells.scope(),
                        crate::content::LogicalCell { x: 6, y: 0, z: 7 }
                    ),
                    Ok(if walkable {
                        crate::content::CollisionClass::Walkable
                    } else {
                        crate::content::CollisionClass::Blocked
                    }),
                );
                Ok(())
            };
            let mut next_id = 1;
            let mut use_target =
                async |owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
                       target| {
                    let command = UseCommand {
                        game_session_id: session,
                        command_id: next_id,
                        item_fence: None,
                    };
                    next_id += 1;
                    let outcome = owner.use_world_object(deps.actor, command, target).await;
                    assert!(
                        outcome.committed.is_none(),
                        "bundle doors publish through domain 17"
                    );
                    assert!(outcome.reward_granted.is_none());
                    outcome.disposition
                };
            assert_pose(closed, 0, false)?;
            let mut view = SessionMapView::default();
            let mut items = SessionItemView::resume(ItemViewContinuity::default()).with_map_view();
            let record_map = matches!(case, Case::Occupancy) && closed == 1629;
            if record_map {
                record_map_wire(&owner, deps.actor, &mut view, &mut items, "before").await?;
            }
            if let Some(recovery) = &recovery {
                owner.evidence = &recovery.evidence;
                let current = crate::durability::fresh_admission::FreshAdmissionStore::from_root(
                    harness.root.clone(),
                )
                .current_session_at(session)
                .await?
                .0;
                admitted.item_fence = crate::gameplay_transport::item_fence_of(current);
                admitted.first_entry = FirstEntryOutcome::Positioned;
                admitted.continuity.selected_capabilities =
                    SelectedCapabilities::select(owner.offered_capabilities(), &[4, 6, 11, 15, 18])
                        .ok_or("bundle map capabilities")?;
                owner
                    .runtime
                    .lock()
                    .await
                    .bind_attacker_lease(deps.actor, session, current.current_character_lease())
                    .map_err(debug)?;
                owner.states.command_ingress.admit(session);
                replay_after_lost_reply(&owner, admitted, target(0)?, target(1)?, open).await?;
                assert_pose(open, 1, true)?;
                continue;
            }
            assert_eq!(
                use_target(&owner, target(0)?).await,
                UseDisposition::Committed
            );
            assert_pose(open, 1, true)?;

            if matches!(case, Case::Occupancy) {
                if record_map {
                    record_map_wire(&owner, deps.actor, &mut view, &mut items, "open").await?;
                }
                place(&owner, admitted, at(6, 0)).await?;
                owner.clock_origin -= WORLD_ACTION_COOLDOWN;
                assert_eq!(
                    use_target(&owner, target(0)?).await,
                    UseDisposition::StaleState
                );
                assert_pose(open, 1, true)?;
                owner.clock_origin -= WORLD_ACTION_COOLDOWN;
                assert_eq!(
                    use_target(&owner, target(1)?).await,
                    UseDisposition::Occupied
                );
                assert_pose(open, 1, true)?;
                place(&owner, admitted, at(7, 0)).await?;

                let retained = GameSessionId::decode(&id(92)).map_err(debug)?;
                let retained_actor = {
                    let mut runtime = owner.runtime.lock().await;
                    let slot = runtime.reserve_fresh_session(retained).map_err(debug)?;
                    let actor = runtime.commit_fresh_session(slot).map_err(debug)?;
                    runtime
                        .initialize_pinned_test_position(actor, at(6, 0))
                        .map_err(debug)?;
                    runtime
                        .record_control_loss(
                            actor,
                            retained,
                            ControlLossMark {
                                epoch: 1,
                                grace_deadline: i64::MAX,
                            },
                        )
                        .map_err(debug)?;
                    actor
                };
                owner.clock_origin -= WORLD_ACTION_COOLDOWN;
                assert_eq!(
                    use_target(&owner, target(1)?).await,
                    UseDisposition::Occupied
                );
                assert_pose(open, 1, true)?;
                owner
                    .runtime
                    .lock()
                    .await
                    .remove_terminal_session(retained, retained_actor)
                    .map_err(debug)?;
                owner.clock_origin -= WORLD_ACTION_COOLDOWN;
                assert_eq!(
                    use_target(&owner, target(1)?).await,
                    UseDisposition::Committed
                );
                assert_pose(closed, 2, false)?;
                if record_map {
                    record_map_wire(&owner, deps.actor, &mut view, &mut items, "close").await?;
                }

                // Seed an actual overlay item on a second Channel map built from the
                // same bytes. The real route must consult the overlay item census.
                let data = oteryn_world_bundle::bundle::read(&bytes)?;
                let mut facts = BundleFacts::palette(&data.manifest, item).map_err(debug)?;
                let mut blocked = std::collections::BTreeSet::new();
                for sector in &data.sectors {
                    facts.push(&data.manifest, sector, &mut blocked);
                }
                facts.finish();
                let overlay = ChannelOverlay::new(
                    std::sync::Arc::new(base),
                    admitted.world_id,
                    admitted.channel_id,
                );
                let mut map = BundleMap {
                    entry_start: start,
                    overlay,
                    facts,
                    floors: Default::default(),
                    spell_tiles: owner.bundle_map().ok_or("bundle map")?.spell_tiles.clone(),
                };
                for (revision, expected) in [
                    (0, UseDisposition::Committed),
                    (1, UseDisposition::Occupied),
                ] {
                    if revision == 1 {
                        map.overlay
                            .add_volatile(
                                door,
                                VolatileItem {
                                    id: coin_item_id,
                                    count: 1,
                                    attributes: Vec::new(),
                                },
                                None,
                            )
                            .map_err(debug)?;
                    }
                    owner.clock_origin -= WORLD_ACTION_COOLDOWN;
                    let outcome = owner
                        .use_bundle_door(
                            deps.actor,
                            UseCommand {
                                game_session_id: session,
                                command_id: 10 + revision,
                                item_fence: None,
                            },
                            &map,
                            &target(revision)?,
                        )
                        .await;
                    assert_eq!(outcome.disposition, expected);
                    assert_eq!(map.facts.object_revision(key), 1);
                    assert_eq!(
                        map.facts
                            .base_entry(door, 1, closed_item_id)
                            .ok_or("door appearance")?
                            .appearance_id,
                        open,
                    );
                    assert!(!map.facts.doors().blocks(door));
                }
            } else {
                // Pin the owner clock at the latest admission so this branch has no
                // dependency on how quickly the test thread is scheduled.
                let real_origin = owner.clock_origin;
                owner.clock_origin = std::time::Instant::now() + std::time::Duration::from_secs(60);
                assert_eq!(
                    use_target(&owner, target(1)?).await,
                    UseDisposition::Exhausted
                );
                assert_pose(open, 1, true)?;
                owner.clock_origin = real_origin - WORLD_ACTION_COOLDOWN;
                assert_eq!(
                    use_target(&owner, object(world.base().digest(), pos(7, 1), 0)?).await,
                    UseDisposition::NothingToUse
                );
                assert_pose(open, 1, true)?;
                owner.clock_origin -= WORLD_ACTION_COOLDOWN;
                assert_eq!(
                    use_target(&owner, target(1)?).await,
                    UseDisposition::Committed
                );
                assert_pose(closed, 2, false)?;
                owner.states.spell_states.lock().await.deaths.push((
                    deps.actor,
                    session,
                    crate::gameplay_transport::actor_spell::PlayerDeath {
                        public_cause: None,
                        occurrence:
                            crate::durability::character_death::PlayerDeathOccurrence::from_bytes(
                                id(99),
                            )
                            .map_err(debug)?,
                        cell: at(7, 0),
                    },
                ));
                owner.clock_origin -= WORLD_ACTION_COOLDOWN;
                assert_eq!(
                    use_target(&owner, target(2)?).await,
                    UseDisposition::Rejected
                );
                assert_pose(closed, 2, false)?;
            }
        }
        drop(authority);
        drop(seal);
        harness.cleanup().await?;
        eprintln!("POSTGRES_CASE_COMPLETED {name}");
        Ok(())
    })
}

async fn replay_after_lost_reply(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    opening: WorldObjectTarget,
    closing: WorldObjectTarget,
    opened_appearance: u16,
) -> TestResult {
    let generation = admitted.continuity.connection_generation;
    let id = admitted.continuity.next_command_id;
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let opening_wire = encode_use_intent(&opening).map_err(debug)?;
    let original_wire = &opening_wire;
    let (end, original) = join_two(
        async move {
            let end = serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS).await;
            drop(server);
            end
        },
        async move {
            let _ = join_map(&mut client).await?;
            send_use(&mut client, generation, id, original_wire).await?;
            // Observe the server's reply at the transport boundary, then drop it without
            // applying it or acknowledging its sequence to the owner.
            let reply = read_use_reply(&mut client, id, CommandStatus::Accepted).await?;
            client.shutdown().await?;
            Ok::<_, Box<dyn std::error::Error>>(reply)
        },
    )
    .await;
    let original = original?;
    assert_eq!(
        decode_use_result(&original).map_err(debug)?,
        UseDisposition::Committed
    );
    let ConnectionEnd::AdmittedThenDisconnected(lost) = end else {
        return Err(format!("expected dropped door connection, got {end:?}").into());
    };
    assert_eq!(
        owner
            .lose_control_for_cause(lost, std::time::Duration::ZERO, None)
            .await,
        ControlLossResult::Recorded
    );
    let token = RecoverySource::token(7)?;
    let resumed = resume_same_session(
        owner,
        admitted.game_session_id,
        &token,
        10,
        admitted.continuity.selected_capabilities.as_slice(),
    )
    .await?;
    assert_eq!(resumed.continuity.connection_generation, generation + 1);
    assert_eq!(resumed.runtime_actor, admitted.runtime_actor);
    assert_eq!(resumed.continuity.next_command_id, id + 1);

    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let closing_wire = encode_use_intent(&closing).map_err(debug)?;
    let (end, replay) = join_two(
        async move {
            let end = serve_admitted(&mut server, resumed, owner, IDLE_LIVENESS).await;
            drop(server);
            end
        },
        async move {
            let map = join_map(&mut client).await?;
            let door = map
                .tiles
                .iter()
                .find(|tile| (tile.position.x, tile.position.y, tile.position.floor) == (6, 0, 7))
                .and_then(|tile| tile.items.get(1))
                .ok_or("resumed door item")?;
            assert_eq!(door.appearance_id, opened_appearance);
            assert_eq!(
                door.origin,
                MapOrigin::BaseOrdinal {
                    ordinal: 1,
                    object_revision: 1
                }
            );

            send_use(&mut client, generation + 1, id, &opening_wire).await?;
            let reply = read_use_reply(&mut client, id, CommandStatus::DuplicateReplay).await?;
            // A fresh ordinal with a still-current object revision would close the door
            // if the stale transport generation reached the route.
            send_use(&mut client, generation, id + 1, &closing_wire).await?;
            Ok::<_, Box<dyn std::error::Error>>(reply)
        },
    )
    .await;
    assert_eq!(replay?, original);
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
    Ok(())
}

async fn join_map(
    client: &mut DuplexStream,
) -> TestResult<oteryn_protocol_oteryn::world_map::WorldMapViewSnapshot> {
    let mut map = None;
    loop {
        let frame = read(client).await?;
        let envelope = decode_wire_envelope(&frame)?;
        match envelope.message_type() {
            MessageType::SnapshotChunk => {
                for domain in decode_snapshot_chunk(envelope.payload())?.1 {
                    if domain.domain_id == 17 {
                        map = Some(decode_world_map_snapshot(domain.payload).map_err(debug)?);
                    }
                }
            }
            MessageType::SnapshotCommit => {
                return map.ok_or_else(|| "bundle map snapshot absent".into());
            }
            _ => {}
        }
    }
}

async fn send_use(
    client: &mut DuplexStream,
    generation: u64,
    id: u64,
    payload: &[u8],
) -> TestResult {
    let frame = encode_client_command(
        generation,
        &ClientCommandValue {
            command_id: id,
            command_type: COMMAND_TYPE_USE_INTENT,
            payload,
        },
    )?;
    crate::gameplay_transport::tcp_tls::write_frame(client, &frame).await?;
    Ok(())
}

async fn read_use_reply(
    client: &mut DuplexStream,
    id: u64,
    status: CommandStatus,
) -> TestResult<Vec<u8>> {
    loop {
        let frame = read(client).await?;
        let envelope = decode_wire_envelope(&frame)?;
        if envelope.message_type() == MessageType::ProtocolError {
            return Err(format!("USE {id} returned a protocol error before {status:?}").into());
        }
        if envelope.message_type() == MessageType::CommandResult {
            let reply = decode_command_result(envelope.payload())?;
            assert_eq!(reply.command_id, id);
            assert_eq!(reply.status, status);
            return Ok(reply.payload.to_vec());
        }
    }
}

async fn record_map_wire(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    actor: crate::foundation::ExactActorRef,
    view: &mut SessionMapView,
    items: &mut SessionItemView,
    phase: &str,
) -> TestResult {
    let update = owner
        .observe_world_map(actor, view, items)
        .await
        .ok_or("bundle view")?
        .map_err(debug)?;
    let bytes = match (phase, update) {
        ("before", Some(MapUpdate::Snapshot(snapshot))) => snapshot.payload,
        ("open" | "close", Some(MapUpdate::Delta(delta))) => delta.payload,
        _ => return Err(format!("expected bundle map wire for {phase}").into()),
    };
    if let Some(directory) = std::env::var_os("M05_MAP_CAPTURE_DIR") {
        std::fs::write(
            std::path::Path::new(&directory).join(format!("m05-{phase}.bin")),
            bytes,
        )?;
    }
    Ok(())
}
