use super::autowalk_fixtures::{COIN, DOOR, at, bundle, object, pos, read, result, send};
use super::fixture::{Harness, debug, id, join_two, run};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::content::channel_content_pin::ChannelContentPin;
use crate::foundation::ChannelRuntimeV1;
use crate::gameplay_transport::ComposedFreshAdmission;
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::{
    AdmittedSession, ConnectionEnd, FirstEntryOutcome, FreshAdmissionAuthority, IDLE_LIVENESS,
    serve_admitted,
};
use crate::map::boot::{BootPins, boot};
use crate::map::facts::ItemDefinition;
use oteryn_protocol_oteryn::world_object::{
    COMMAND_TYPE_USE_INTENT, UseDisposition, decode_use_result, encode_use_intent,
};
use oteryn_protocol_oteryn::world_spatial::{StepDirection, encode_step_intent};
use oteryn_protocol_oteryn::{MessageType, decode_state_delta, decode_wire_envelope};
use std::time::Duration;
use tokio::io::{AsyncWriteExt, DuplexStream};

#[derive(Clone, Copy)]
enum Case {
    Diagonal,
    Cooldown,
    ManualStep,
    MoveSource,
    DeniedUse,
    DeniedMove,
    UnavailableUse,
    UnavailableMove,
    LostMoveReply,
    BusyBeforeStep,
    BusyAfterStep,
    SupersededUse { steps: u8 },
}

#[test]
fn diagonal_use_commits_from_one_tile_away_on_both_axes() -> TestResult {
    // Crystal 201189f8 src/lua/creature/actions.cpp:269-280 accepts same-floor diagonal reach.
    scenario(
        "diagonal_use_commits_from_one_tile_away_on_both_axes",
        Case::Diagonal,
    )
}

#[test]
fn far_use_stops_adjacent_and_retries_after_the_walk_cooldown() -> TestResult {
    // Crystal 201189f8 src/game/game.cpp:4222-4235 queues the 400 ms next-walk action.
    scenario(
        "far_use_stops_adjacent_and_retries_after_the_walk_cooldown",
        Case::Cooldown,
    )
}

#[test]
fn manual_step_cancels_pending_use_before_executing_the_step() -> TestResult {
    // Crystal 201189f8 src/game/game.cpp:3807-3817 clears the next-walk action on manual movement.
    scenario(
        "manual_step_cancels_pending_use_before_executing_the_step",
        Case::ManualStep,
    )
}

#[test]
fn move_approaches_source_before_refusing_distant_destination() -> TestResult {
    // Crystal 201189f8 src/game/game.cpp:1964-1989 approaches the source before
    // checking ordinary destination range at :2055-2058.
    scenario(
        "move_approaches_source_before_refusing_distant_destination",
        Case::MoveSource,
    )
}

#[test]
fn pending_use_refuses_when_input_closes_after_one_step() -> TestResult {
    scenario(
        "pending_use_refuses_when_input_closes_after_one_step",
        Case::DeniedUse,
    )
}

#[test]
fn pending_move_keeps_too_far_when_input_closes_after_one_step() -> TestResult {
    scenario(
        "pending_move_keeps_too_far_when_input_closes_after_one_step",
        Case::DeniedMove,
    )
}

#[test]
fn lost_successful_move_reply_replays_moved_without_a_second_coin() -> TestResult {
    scenario(
        "lost_successful_move_reply_replays_moved_without_a_second_coin",
        Case::LostMoveReply,
    )
}

#[test]
fn pending_use_refuses_when_the_next_step_precondition_times_out() -> TestResult {
    scenario(
        "pending_use_refuses_when_the_next_step_precondition_times_out",
        Case::UnavailableUse,
    )
}

#[test]
fn pending_move_refuses_when_the_next_step_precondition_times_out() -> TestResult {
    scenario(
        "pending_move_refuses_when_the_next_step_precondition_times_out",
        Case::UnavailableMove,
    )
}

#[test]
fn pending_use_waits_for_the_holder_before_the_first_step() -> TestResult {
    scenario(
        "pending_use_waits_for_the_holder_before_the_first_step",
        Case::BusyBeforeStep,
    )
}

#[test]
fn pending_use_waits_for_the_holder_after_a_paced_step() -> TestResult {
    scenario(
        "pending_use_waits_for_the_holder_after_a_paced_step",
        Case::BusyAfterStep,
    )
}

#[test]
fn new_generation_fences_the_old_pending_door_use() -> TestResult {
    scenario(
        "new_generation_fences_the_old_pending_door_use",
        Case::SupersededUse { steps: 1 },
    )
}

#[test]
fn new_generation_fences_pending_door_use_during_the_retry_cooldown() -> TestResult {
    scenario(
        "new_generation_fences_pending_door_use_during_the_retry_cooldown",
        Case::SupersededUse { steps: 2 },
    )
}

fn scenario(name: &'static str, case: Case) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(name, 64 << 20, move || {
        postgres_case(name, case)
    })
}

fn postgres_case(name: &'static str, case: Case) -> TestResult {
    let (start_x, start_y) = match case {
        Case::Diagonal => (0, 5),
        Case::Cooldown
        | Case::ManualStep
        | Case::DeniedUse
        | Case::UnavailableUse
        | Case::BusyBeforeStep
        | Case::BusyAfterStep
        | Case::SupersededUse { .. } => (1, 3),
        Case::MoveSource | Case::DeniedMove | Case::UnavailableMove | Case::LostMoveReply => (1, 1),
    };
    run(async move |admin| {
        let h = Harness::create_with_admission_seed(admin, "m02_use_parity", true, false).await?;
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
        let base = crate::map::load(&bytes, &pins).map_err(debug)?;
        let world = boot(
            &bytes,
            &BootPins {
                map_revision: crate::map::overlay::map_revision(&base),
                bundle: pins,
                start: pos(start_x.try_into()?, start_y.try_into()?),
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
        let frame = world.frame_binding_digest(deps.admitted.world_id);
        deps.combat_room = Some(
            deps.room
                .bundle_view(
                    cells.clone(),
                    frame,
                    world.map_revision_digest(),
                    crate::content::NativeEntryStart {
                        x: start_x,
                        y: start_y,
                        floor: 7,
                    },
                )
                .ok_or("bundle combat room")?,
        );
        let channel_pin = ChannelContentPin::from_activation(
            deps.admitted.world_id,
            1,
            active.identity().server_artifact_digest(),
            active.identity().client_artifact_digest(),
            frame,
            world.map_revision_digest(),
            (start_x, start_y, 7),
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
            .initialize_pinned_test_position(deps.actor, at(start_x, start_y))
            .map_err(debug)?;
        deps.runtime = tokio::sync::Mutex::new(runtime);
        let recovery = if matches!(case, Case::LostMoveReply | Case::SupersededUse { .. }) {
            let source = super::house_transfer_fixtures::RecoverySource::start(&h).await?;
            super::house_transfer_fixtures::prepare_owned_session(&h).await?;
            Some(source)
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
        let mut owner = deps.owner(&h, &authority);
        owner.active_generation = Some(active);
        if let Some(recovery) = &recovery {
            owner.evidence = &recovery.evidence;
        }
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
            .bind(active.identity().client_artifact_digest().as_slice()).bind(frame.as_slice()).execute(&h.pool).await?;
        let mut admitted = deps.admitted;
        admitted.runtime_actor = Some(deps.actor);
        admitted.first_entry = FirstEntryOutcome::Positioned;
        admitted.item_fence = Some(fence);
        admitted.continuity.selected_capabilities =
            SelectedCapabilities::select(owner.offered_capabilities(), &[4, 6, 11, 15, 18, 31])
                .ok_or("world interaction capabilities")?;
        if matches!(
            case,
            Case::MoveSource | Case::DeniedMove | Case::UnavailableMove | Case::LostMoveReply
        ) {
            super::item_look_fixtures::seed_main_backpack(&h, &[]).await?;
        }
        owner
            .runtime
            .lock()
            .await
            .bind_attacker_lease(
                deps.actor,
                admitted.game_session_id,
                current.current_character_lease(),
            )
            .map_err(debug)?;
        if matches!(case, Case::LostMoveReply) {
            let outcome = lost_move_reply(&owner, admitted).await;
            if outcome.is_ok() {
                let bag = h
                    .root
                    .read_character_backpack(&authority, fence.character_id)
                    .await?
                    .ok_or("backpack after replay")?;
                assert_eq!(bag.entries.len(), 1);
                assert_eq!(bag.entries[0].item.definition.production_key, COIN);
                assert_eq!(bag.entries[0].item.quantity, 1);
                let receipts: i64 =
                    sqlx::query_scalar("SELECT count(*) FROM game_item_loop_move_receipts")
                        .fetch_one(&h.pool)
                        .await?;
                assert_eq!(receipts, 1);
            }
            drop(owner);
            drop(authority);
            drop(seal);
            let cleanup = h.cleanup().await;
            outcome?;
            cleanup?;
            eprintln!("POSTGRES_CASE_COMPLETED {name}");
            return Ok(());
        }
        let (end, outcome) = if let Case::SupersededUse { steps } = case {
            superseded_use(&owner, admitted, world.base().digest(), steps).await?
        } else if matches!(case, Case::BusyBeforeStep | Case::BusyAfterStep) {
            busy_walk(
                &owner,
                admitted,
                world.base().digest(),
                matches!(case, Case::BusyAfterStep),
            )
            .await?
        } else {
            let (server, mut client) = tokio::io::duplex(1 << 20);
            let mut server = super::wire_ready_fixtures::ready_input(server, owner.root);
            let client_flow = async {
                let outcome =
                    exercise(&mut client, world.base().digest(), case, &owner, admitted).await;
                client.shutdown().await?;
                outcome
            };
            join_two(
                serve_admitted(&mut server, admitted, &owner, IDLE_LIVENESS),
                client_flow,
            )
            .await
        };
        let position = owner
            .runtime
            .lock()
            .await
            .borrow_movement_position()
            .read(deps.actor)
            .map_err(debug)?
            .position();
        if matches!(
            case,
            Case::MoveSource | Case::DeniedMove | Case::UnavailableMove
        ) {
            let bag = h
                .root
                .read_character_backpack(&authority, fence.character_id)
                .await?
                .ok_or("backpack")?;
            assert!(bag.entries.is_empty());
            let (mints, transfers): (i64, i64) = sqlx::query_as(
                "SELECT (SELECT count(*) FROM game_map_item_mint_receipts),
                        (SELECT count(*) FROM game_item_loop_move_receipts)",
            )
            .fetch_one(&h.pool)
            .await?;
            assert_eq!((mints, transfers), (0, 0));
        }
        let doors = world.facts().doors();
        let key = crate::map::view::placement_key(pos(1, 6), 1).ok_or("door placement")?;
        assert!(doors.contains(key));
        let door_revision = doors.revision(key);
        drop(owner);
        drop(authority);
        drop(seal);
        let cleanup = h.cleanup().await;
        outcome?;
        cleanup?;
        assert!(
            matches!(end, ConnectionEnd::AdmittedThenDisconnected(_)),
            "{end:?}"
        );
        assert_eq!(
            position,
            match case {
                Case::Diagonal => at(0, 5),
                Case::Cooldown | Case::BusyBeforeStep | Case::BusyAfterStep => at(1, 5),
                Case::ManualStep => at(0, 4),
                Case::MoveSource | Case::DeniedUse | Case::UnavailableUse => at(1, 4),
                Case::SupersededUse { steps } => at(1, 3 + i32::from(steps)),
                Case::DeniedMove | Case::UnavailableMove => at(1, 2),
                Case::LostMoveReply => return Err("expected a live reply case".into()),
            }
        );
        assert_eq!(
            door_revision,
            u64::from(matches!(
                case,
                Case::Diagonal | Case::Cooldown | Case::BusyBeforeStep | Case::BusyAfterStep
            ))
        );
        eprintln!("POSTGRES_CASE_COMPLETED {name}");
        Ok(())
    })
}

async fn exercise(
    client: &mut DuplexStream,
    digest: [u8; 32],
    case: Case,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult {
    let gate = &owner.states.input_gate;
    if matches!(
        case,
        Case::MoveSource | Case::DeniedMove | Case::UnavailableMove
    ) {
        return exercise_move(client, case, gate).await;
    }

    while decode_wire_envelope(&read(client).await?)?.message_type() != MessageType::SnapshotCommit
    {
    }
    send(
        client,
        1,
        COMMAND_TYPE_USE_INTENT,
        &encode_use_intent(&object(digest, pos(1, 6), 0)?).map_err(debug)?,
    )
    .await?;

    match case {
        Case::Diagonal => {
            let (payload, steps) = result(client, 1).await?;
            assert_eq!(
                decode_use_result(&payload).map_err(debug)?,
                UseDisposition::Committed
            );
            assert_eq!(steps, 0, "diagonal adjacency needs no approach step");
        }
        Case::Cooldown => {
            wait_for_step(client).await?;
            wait_for_step(client).await?;
            let pace_due = owner
                .actor_step_deadline(admitted.runtime_actor.ok_or("walking actor")?)
                .await
                .ok_or("the final walk step has a pacing deadline")?;
            let (payload, extra) = result(client, 1).await?;
            assert_eq!(
                decode_use_result(&payload).map_err(debug)?,
                UseDisposition::Committed
            );
            assert_eq!(extra, 0, "USE stops one tile from the door");
            assert!(
                tokio::time::Instant::now() >= pace_due + Duration::from_millis(400),
                "the USE retried before the 400 ms walk cooldown elapsed",
            );
        }
        Case::ManualStep => {
            wait_for_step(client).await?;
            send(client, 2, 1, &encode_step_intent(StepDirection::West)).await?;
            let (payload, extra) = result(client, 1).await?;
            assert_eq!(
                decode_use_result(&payload).map_err(debug)?,
                UseDisposition::TooFar
            );
            assert_eq!(extra, 0, "the pending USE stops before the manual step");
            let (payload, steps) = result(client, 2).await?;
            assert_eq!(
                oteryn_protocol_oteryn::world_spatial::decode_step_result(&payload)
                    .map_err(debug)?,
                oteryn_protocol_oteryn::world_spatial::StepDisposition::Moved,
            );
            assert_eq!(steps, 0, "the step result precedes its position delta");
            wait_for_step(client).await?;
        }
        Case::DeniedUse | Case::UnavailableUse => {
            wait_for_step(client).await?;
            let _blocked_gate = if matches!(case, Case::UnavailableUse) {
                Some(gate.hold_test_writer().await)
            } else {
                gate.quiesce().await;
                None
            };
            assert_use_unavailable(client).await?;
        }
        Case::MoveSource
        | Case::DeniedMove
        | Case::UnavailableMove
        | Case::LostMoveReply
        | Case::BusyBeforeStep
        | Case::BusyAfterStep
        | Case::SupersededUse { .. } => {
            return Err("expected a USE case".into());
        }
    }
    Ok(())
}

async fn wait_for_step(client: &mut DuplexStream) -> TestResult {
    loop {
        let frame = read(client).await?;
        let envelope = decode_wire_envelope(&frame)?;
        match envelope.message_type() {
            MessageType::StateDelta if decode_state_delta(envelope.payload())?.domain_id == 1 => {
                return Ok(());
            }
            MessageType::CommandResult => {
                let reply = oteryn_protocol_oteryn::decode_command_result(envelope.payload())?;
                return Err(format!("command ended before the expected step: {reply:?}").into());
            }
            _ => {}
        }
    }
}

async fn exercise_move(
    client: &mut DuplexStream,
    case: Case,
    gate: &crate::gameplay_transport::input_gate::InputGate,
) -> TestResult {
    use oteryn_protocol_oteryn::item_view::{
        COMMAND_TYPE_ITEM_MOVE_INTENT, ItemMoveDestination, ItemMoveIntent, ItemMoveOutcome,
        WorldTilePosition, decode_item_move_result_for, encode_item_move_intent_for,
    };
    let coin = coin_from_snapshot(client).await?;
    let destination = if matches!(case, Case::MoveSource) {
        ItemMoveDestination::Ground(WorldTilePosition {
            x: 7,
            y: 5,
            floor: 7,
        })
    } else {
        ItemMoveDestination::MainBackpack
    };
    let payload = encode_item_move_intent_for(
        &ItemMoveIntent {
            source: coin,
            destination,
        },
        MOVE_SELECTION,
    )
    .map_err(debug)?;
    send(client, 1, COMMAND_TYPE_ITEM_MOVE_INTENT, &payload).await?;
    wait_for_step(client).await?;
    let _blocked_gate = if matches!(case, Case::UnavailableMove) {
        Some(gate.hold_test_writer().await)
    } else {
        if matches!(case, Case::DeniedMove) {
            gate.quiesce().await;
        }
        None
    };
    let (expected, remaining) = match case {
        Case::UnavailableMove => (ItemMoveOutcome::Rejected, 0),
        Case::DeniedMove => (ItemMoveOutcome::TooFar, 0),
        Case::MoveSource => (ItemMoveOutcome::TooFar, 2),
        _ => return Err("expected a MOVE refusal case".into()),
    };
    let (payload, steps) = result(client, 1).await?;
    assert_eq!(
        decode_item_move_result_for(&payload, MOVE_SELECTION).map_err(debug)?,
        expected
    );
    assert_eq!(steps, remaining);
    Ok(())
}

const MOVE_SELECTION: oteryn_protocol_oteryn::item_view::ItemMoveSelection =
    oteryn_protocol_oteryn::item_view::ItemMoveSelection {
        world_interaction: true,
        equip_drop: false,
        container_tree: false,
        manual_sort: false,
    };

async fn coin_from_snapshot(
    client: &mut DuplexStream,
) -> TestResult<oteryn_protocol_oteryn::item_view::ItemHandle> {
    use oteryn_protocol_oteryn::decode_snapshot_chunk;
    use oteryn_protocol_oteryn::world_map::{
        MapOrigin, STATE_DOMAIN_WORLD_MAP_VIEW, decode_world_map_snapshot,
    };

    let mut coin = None;
    loop {
        let frame = read(client).await?;
        let envelope = decode_wire_envelope(&frame)?;
        match envelope.message_type() {
            MessageType::SnapshotChunk => {
                for domain in decode_snapshot_chunk(envelope.payload())?.1 {
                    if domain.domain_id == STATE_DOMAIN_WORLD_MAP_VIEW {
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
            }
            MessageType::SnapshotCommit => break,
            _ => {}
        }
    }
    coin.ok_or_else(|| "map coin handle missing from join snapshot".into())
}

async fn lost_move_reply(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult {
    use crate::gameplay_transport::connection::ControlLossResult;
    use crate::gameplay_transport::tcp_tls::{FAIL_FRAME_WRITE, write_frame};
    use oteryn_protocol_oteryn::item_view::{
        COMMAND_TYPE_ITEM_MOVE_INTENT, ItemMoveDestination, ItemMoveIntent, ItemMoveOutcome,
        decode_item_move_result_for, encode_item_move_intent_for,
    };
    use oteryn_protocol_oteryn::{
        ClientCommandValue, CommandStatus, decode_command_result, encode_client_command,
    };
    use std::io::ErrorKind;

    let (server, mut client) = tokio::io::duplex(1 << 20);
    let serve = async {
        let mut server = super::wire_ready_fixtures::ready_input(server, owner.root);
        let end = FAIL_FRAME_WRITE
            .scope(
                |frame| {
                    decode_wire_envelope(frame).is_ok_and(|envelope| {
                        envelope.message_type() == MessageType::CommandResult
                            && decode_command_result(envelope.payload()).is_ok_and(|reply| {
                                reply.command_id == 1
                                    && reply.status == CommandStatus::Accepted
                                    && decode_item_move_result_for(reply.payload, MOVE_SELECTION)
                                        .ok()
                                        == Some(ItemMoveOutcome::Moved)
                            })
                    })
                },
                serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS),
            )
            .await;
        drop(server);
        end
    };
    let drive = async move {
        let source = coin_from_snapshot(&mut client).await?;
        let payload = encode_item_move_intent_for(
            &ItemMoveIntent {
                source,
                destination: ItemMoveDestination::MainBackpack,
            },
            MOVE_SELECTION,
        )
        .map_err(debug)?;
        send(&mut client, 1, COMMAND_TYPE_ITEM_MOVE_INTENT, &payload).await?;
        for _ in 0..3 {
            wait_for_step(&mut client).await?;
        }
        loop {
            match read(&mut client).await {
                Ok(frame) => {
                    let envelope = decode_wire_envelope(&frame)?;
                    if envelope.message_type() == MessageType::CommandResult {
                        let reply = decode_command_result(envelope.payload())?;
                        return Err(format!(
                            "the original MOVE result reached the client: {reply:?}"
                        )
                        .into());
                    }
                    if envelope.message_type() == MessageType::StateDelta {
                        assert_ne!(
                            decode_state_delta(envelope.payload())?.domain_id,
                            1,
                            "MOVE walked past its source"
                        );
                    }
                }
                Err(error)
                    if error
                        .downcast_ref::<std::io::Error>()
                        .is_some_and(|io| io.kind() == ErrorKind::UnexpectedEof) =>
                {
                    break;
                }
                Err(error) => return Err(error),
            }
        }
        Ok::<_, Box<dyn std::error::Error>>(payload)
    };
    let (end, payload) = join_two(serve, drive).await;
    let payload = payload?;
    let ConnectionEnd::AdmittedThenDisconnected(lost) = end else {
        return Err(format!("lost MOVE reply ended with {end:?}").into());
    };
    assert_eq!(lost.continuity.next_command_id, 2);
    assert_eq!(
        owner
            .lose_control_for_cause(lost, Duration::ZERO, None)
            .await,
        ControlLossResult::Recorded,
    );
    let token = super::house_transfer_fixtures::RecoverySource::token(81)?;
    let resumed = super::house_transfer_fixtures::resume_same_session(
        owner,
        lost.game_session_id,
        &token,
        81,
        lost.continuity.selected_capabilities.as_slice(),
    )
    .await?;
    let generation = resumed.continuity.connection_generation;
    assert_eq!(generation, lost.continuity.connection_generation + 1);
    assert_eq!(resumed.continuity.next_command_id, 2);
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let drive = async {
        let duplicate = encode_client_command(
            generation,
            &ClientCommandValue {
                command_id: 1,
                command_type: COMMAND_TYPE_ITEM_MOVE_INTENT,
                payload: &payload,
            },
        )?;
        write_frame(&mut client, &duplicate).await?;
        let outcome = async {
            loop {
                let frame = read(&mut client).await?;
                let envelope = decode_wire_envelope(&frame)?;
                if envelope.message_type() == MessageType::CommandResult {
                    let reply = decode_command_result(envelope.payload())?;
                    assert_eq!(envelope.connection_generation(), generation);
                    assert_eq!(reply.command_id, 1);
                    assert_eq!(reply.status, CommandStatus::DuplicateReplay);
                    assert_eq!(
                        decode_item_move_result_for(reply.payload, MOVE_SELECTION)
                            .map_err(debug)?,
                        ItemMoveOutcome::Moved
                    );
                    break;
                }
                if envelope.message_type() == MessageType::StateDelta {
                    assert_ne!(
                        decode_state_delta(envelope.payload())?.domain_id,
                        1,
                        "replay must not walk again"
                    );
                }
            }
            Ok::<_, Box<dyn std::error::Error>>(())
        }
        .await;
        client.shutdown().await?;
        outcome
    };
    let (end, outcome) = join_two(
        serve_admitted(&mut server, resumed, owner, IDLE_LIVENESS),
        drive,
    )
    .await;
    outcome?;
    assert!(
        matches!(end, ConnectionEnd::AdmittedThenDisconnected(_)),
        "{end:?}"
    );
    Ok(())
}

async fn assert_use_unavailable(client: &mut DuplexStream) -> TestResult {
    use oteryn_protocol_oteryn::{CommandStatus, decode_command_result};
    loop {
        let frame = read(client).await?;
        let envelope = decode_wire_envelope(&frame)?;
        match envelope.message_type() {
            MessageType::CommandResult => {
                let reply = decode_command_result(envelope.payload())?;
                assert_eq!(reply.command_id, 1);
                assert_eq!(reply.status, CommandStatus::Rejected);
                assert_eq!(
                    decode_use_result(reply.payload).map_err(debug)?,
                    UseDisposition::Rejected,
                );
                return Ok(());
            }
            MessageType::StateDelta => {
                assert_ne!(
                    decode_state_delta(envelope.payload())?.domain_id,
                    1,
                    "the failed precondition prevents another step"
                );
            }
            _ => {}
        }
    }
}

async fn busy_walk(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    digest: [u8; 32],
    after_first: bool,
) -> TestResult<(ConnectionEnd, TestResult)> {
    use crate::durability::DurabilityRoot;
    use crate::gameplay_transport::paced_movement::STEP_PREFLIGHT_BARRIER;
    use std::sync::Arc;
    use tokio::sync::Notify;

    let barrier = Arc::new((Notify::new(), Notify::new()));
    let waiter = &Notify::new();
    let armed = &std::cell::Cell::new(false);
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let mut trade = admitted.item_fence.ok_or("character fence")?;
    trade.character_id = crate::domain::CharacterId::from_bytes(id(73)).map_err(debug)?;
    trade.game_session_id = crate::foundation::GameSessionId::decode(&id(84)).map_err(debug)?;
    let actor = admitted.runtime_actor.ok_or("walking actor")?;
    let server_barrier = Arc::clone(&barrier);
    let serve = DurabilityRoot::with_holder_owner(async {
        let mut serving = std::pin::pin!(STEP_PREFLIGHT_BARRIER.scope(
            server_barrier,
            serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS),
        ));
        std::future::poll_fn(|context| {
            let status = std::future::Future::poll(serving.as_mut(), context);
            if armed.get() && owner.root.has_holder_waiter() {
                waiter.notify_one();
            }
            status
        })
        .await
    });
    let drive = DurabilityRoot::with_holder_owner(async move {
        let outcome = async {
            while decode_wire_envelope(&read(&mut client).await?)?.message_type()
                != MessageType::SnapshotCommit
            {}
            send(
                &mut client,
                1,
                COMMAND_TYPE_USE_INTENT,
                &encode_use_intent(&object(digest, pos(1, 6), 0)?).map_err(debug)?,
            )
            .await?;
            for index in 0..2 {
                tokio::time::timeout(Duration::from_secs(5), barrier.0.notified()).await?;
                if index == usize::from(after_first) {
                    let pass = owner.root.issue_ready_semantic_pass().await?;
                    let binding = owner.runtime.lock().await.binding();
                    owner
                        .states
                        .player_trades
                        .retain_test_request(binding, trade)?;
                    armed.set(true);
                    barrier.1.notify_one();
                    let waiting =
                        tokio::time::timeout(Duration::from_secs(1), waiter.notified()).await;
                    armed.set(false);
                    let position = owner
                        .runtime
                        .lock()
                        .await
                        .borrow_movement_position()
                        .read(actor)
                        .map_err(debug)?
                        .position();
                    owner
                        .states
                        .player_trades
                        .remove_test_request(trade.game_session_id)?;
                    pass.run(|_, _| Box::pin(async { Ok(()) })).await?;
                    waiting?;
                    assert_eq!(position, at(1, if after_first { 4 } else { 3 }));
                } else {
                    barrier.1.notify_one();
                }
                wait_for_step(&mut client).await?;
            }
            let (payload, steps) = result(&mut client, 1).await?;
            assert_eq!(
                decode_use_result(&payload).map_err(debug)?,
                UseDisposition::Committed
            );
            assert_eq!(steps, 0, "the retry must not repeat either step");
            Ok::<_, Box<dyn std::error::Error>>(())
        }
        .await;
        client.shutdown().await?;
        outcome
    });
    Ok(tokio::time::timeout(Duration::from_secs(25), join_two(serve, drive)).await?)
}

async fn superseded_use(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    digest: [u8; 32],
    steps_before_replacement: u8,
) -> TestResult<(ConnectionEnd, TestResult)> {
    use super::house_transfer_fixtures::{RecoverySource, resume_same_session};
    use crate::gameplay_transport::connection::{
        ControlLossResult, serve::PAUSE_ITEM_WALK_AFTER_STEP,
    };
    use std::{cell::Cell, sync::Arc};

    let release = Arc::new(tokio::sync::Notify::new());
    let (server, mut client) = tokio::io::duplex(1 << 20);
    let mut server = super::wire_ready_fixtures::ready_input(server, owner.root);
    let serve = async {
        let end = PAUSE_ITEM_WALK_AFTER_STEP
            .scope(
                (Cell::new(steps_before_replacement), Arc::clone(&release)),
                serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS),
            )
            .await;
        drop(server);
        end
    };
    let drive = async {
        while decode_wire_envelope(&read(&mut client).await?)?.message_type()
            != MessageType::SnapshotCommit
        {}
        send(
            &mut client,
            1,
            COMMAND_TYPE_USE_INTENT,
            &encode_use_intent(&object(digest, pos(1, 6), 0)?).map_err(debug)?,
        )
        .await?;
        for _ in 0..steps_before_replacement {
            wait_for_step(&mut client).await?;
        }
        assert!(owner.command_controller_current(admitted).await);
        assert_eq!(
            owner
                .lose_control_for_cause(admitted, Duration::ZERO, None)
                .await,
            ControlLossResult::Recorded,
        );
        let successor = resume_same_session(
            owner,
            admitted.game_session_id,
            &RecoverySource::token(82)?,
            82,
            admitted.continuity.selected_capabilities.as_slice(),
        )
        .await?;
        assert_eq!(successor.runtime_actor, admitted.runtime_actor);
        assert_eq!(
            successor.continuity.connection_generation,
            admitted.continuity.connection_generation + 1
        );
        let durable =
            crate::durability::fresh_admission::FreshAdmissionStore::from_root(owner.root.clone())
                .current_session_at(admitted.game_session_id)
                .await?
                .0;
        assert_eq!(
            crate::gameplay_transport::item_fence_of(durable).ok_or("durable successor fence")?,
            successor.item_fence.ok_or("runtime successor fence")?,
        );
        assert!(owner.command_controller_current(successor).await);
        assert!(!owner.command_controller_current(admitted).await);
        release.notify_one();

        let (payload, steps) = result(&mut client, 1).await?;
        assert_eq!(
            decode_use_result(&payload).map_err(debug)?,
            UseDisposition::TooFar,
        );
        assert_eq!(steps, 0, "the old transport must not advance");
        client.shutdown().await?;
        Ok(())
    };
    Ok(tokio::time::timeout(Duration::from_secs(25), join_two(serve, drive)).await?)
}
use super::autowalk_fixtures::{COIN, DOOR, at, bundle, object, pos, read, result, send};
use super::fixture::{Harness, debug, id, join_two, run};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::content::channel_content_pin::ChannelContentPin;
use crate::foundation::ChannelRuntimeV1;
use crate::gameplay_transport::ComposedFreshAdmission;
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::{
    AdmittedSession, ConnectionEnd, FirstEntryOutcome, FreshAdmissionAuthority, IDLE_LIVENESS,
    serve_admitted,
};
use crate::map::boot::{BootPins, boot};
use crate::map::facts::ItemDefinition;
use oteryn_protocol_oteryn::world_object::{
    COMMAND_TYPE_USE_INTENT, UseDisposition, decode_use_result, encode_use_intent,
};
use oteryn_protocol_oteryn::world_spatial::{StepDirection, encode_step_intent};
use oteryn_protocol_oteryn::{MessageType, decode_state_delta, decode_wire_envelope};
use std::time::Duration;
use tokio::io::{AsyncWriteExt, DuplexStream};

#[derive(Clone, Copy)]
enum Case {
    Diagonal,
    Cooldown,
    ManualStep,
    MoveSource,
    DeniedUse,
    DeniedMove,
    UnavailableUse,
    UnavailableMove,
    LostMoveReply,
    BusyBeforeStep,
    BusyAfterStep,
    SupersededUse { steps: u8 },
}

#[test]
fn diagonal_use_commits_from_one_tile_away_on_both_axes() -> TestResult {
    // Crystal 201189f8 src/lua/creature/actions.cpp:269-280 accepts same-floor diagonal reach.
    scenario(
        "diagonal_use_commits_from_one_tile_away_on_both_axes",
        Case::Diagonal,
    )
}

#[test]
fn far_use_stops_adjacent_and_retries_after_the_walk_cooldown() -> TestResult {
    // Crystal 201189f8 src/game/game.cpp:4222-4235 queues the 400 ms next-walk action.
    scenario(
        "far_use_stops_adjacent_and_retries_after_the_walk_cooldown",
        Case::Cooldown,
    )
}

#[test]
fn manual_step_cancels_pending_use_before_executing_the_step() -> TestResult {
    // Crystal 201189f8 src/game/game.cpp:3807-3817 clears the next-walk action on manual movement.
    scenario(
        "manual_step_cancels_pending_use_before_executing_the_step",
        Case::ManualStep,
    )
}

#[test]
fn move_approaches_source_before_refusing_distant_destination() -> TestResult {
    // Crystal 201189f8 src/game/game.cpp:1964-1989 approaches the source before
    // checking ordinary destination range at :2055-2058.
    scenario(
        "move_approaches_source_before_refusing_distant_destination",
        Case::MoveSource,
    )
}

#[test]
fn pending_use_refuses_when_input_closes_after_one_step() -> TestResult {
    scenario(
        "pending_use_refuses_when_input_closes_after_one_step",
        Case::DeniedUse,
    )
}

#[test]
fn pending_move_keeps_too_far_when_input_closes_after_one_step() -> TestResult {
    scenario(
        "pending_move_keeps_too_far_when_input_closes_after_one_step",
        Case::DeniedMove,
    )
}

#[test]
fn lost_successful_move_reply_replays_moved_without_a_second_coin() -> TestResult {
    scenario(
        "lost_successful_move_reply_replays_moved_without_a_second_coin",
        Case::LostMoveReply,
    )
}

#[test]
fn pending_use_refuses_when_the_next_step_precondition_times_out() -> TestResult {
    scenario(
        "pending_use_refuses_when_the_next_step_precondition_times_out",
        Case::UnavailableUse,
    )
}

#[test]
fn pending_move_refuses_when_the_next_step_precondition_times_out() -> TestResult {
    scenario(
        "pending_move_refuses_when_the_next_step_precondition_times_out",
        Case::UnavailableMove,
    )
}

#[test]
fn pending_use_waits_for_the_holder_before_the_first_step() -> TestResult {
    scenario(
        "pending_use_waits_for_the_holder_before_the_first_step",
        Case::BusyBeforeStep,
    )
}

#[test]
fn pending_use_waits_for_the_holder_after_a_paced_step() -> TestResult {
    scenario(
        "pending_use_waits_for_the_holder_after_a_paced_step",
        Case::BusyAfterStep,
    )
}

#[test]
fn new_generation_fences_the_old_pending_door_use() -> TestResult {
    scenario(
        "new_generation_fences_the_old_pending_door_use",
        Case::SupersededUse { steps: 1 },
    )
}

#[test]
fn new_generation_fences_pending_door_use_during_the_retry_cooldown() -> TestResult {
    scenario(
        "new_generation_fences_pending_door_use_during_the_retry_cooldown",
        Case::SupersededUse { steps: 2 },
    )
}

fn scenario(name: &'static str, case: Case) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(name, 64 << 20, move || {
        postgres_case(name, case)
    })
}

fn postgres_case(name: &'static str, case: Case) -> TestResult {
    let (start_x, start_y) = match case {
        Case::Diagonal => (0, 5),
        Case::Cooldown
        | Case::ManualStep
        | Case::DeniedUse
        | Case::UnavailableUse
        | Case::BusyBeforeStep
        | Case::BusyAfterStep
        | Case::SupersededUse { .. } => (1, 3),
        Case::MoveSource | Case::DeniedMove | Case::UnavailableMove | Case::LostMoveReply => (1, 1),
    };
    run(async move |admin| {
        let h = Harness::create_with_admission_seed(admin, "m02_use_parity", true, false).await?;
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
        let base = crate::map::load(&bytes, &pins).map_err(debug)?;
        let world = boot(
            &bytes,
            &BootPins {
                map_revision: crate::map::overlay::map_revision(&base),
                bundle: pins,
                start: pos(start_x.try_into()?, start_y.try_into()?),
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
        let frame = world.frame_binding_digest(deps.admitted.world_id);
        deps.combat_room = Some(
            deps.room
                .bundle_view(
                    cells.clone(),
                    frame,
                    world.map_revision_digest(),
                    crate::content::NativeEntryStart {
                        x: start_x,
                        y: start_y,
                        floor: 7,
                    },
                )
                .ok_or("bundle combat room")?,
        );
        let channel_pin = ChannelContentPin::from_activation(
            deps.admitted.world_id,
            1,
            active.identity().server_artifact_digest(),
            active.identity().client_artifact_digest(),
            frame,
            world.map_revision_digest(),
            (start_x, start_y, 7),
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
            .initialize_pinned_test_position(deps.actor, at(start_x, start_y))
            .map_err(debug)?;
        deps.runtime = tokio::sync::Mutex::new(runtime);
        let recovery = if matches!(case, Case::LostMoveReply) {
            let source = super::house_transfer_fixtures::RecoverySource::start(&h).await?;
            super::house_transfer_fixtures::prepare_owned_session(&h).await?;
            Some(source)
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
        let mut owner = deps.owner(&h, &authority);
        owner.active_generation = Some(active);
        if let Some(recovery) = &recovery {
            owner.evidence = &recovery.evidence;
        }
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
            .bind(active.identity().client_artifact_digest().as_slice()).bind(frame.as_slice()).execute(&h.pool).await?;
        let mut admitted = deps.admitted;
        admitted.runtime_actor = Some(deps.actor);
        admitted.first_entry = FirstEntryOutcome::Positioned;
        admitted.item_fence = Some(fence);
        admitted.continuity.selected_capabilities =
            SelectedCapabilities::select(owner.offered_capabilities(), &[4, 6, 11, 15, 18, 31])
                .ok_or("world interaction capabilities")?;
        if matches!(
            case,
            Case::MoveSource | Case::DeniedMove | Case::UnavailableMove | Case::LostMoveReply
        ) {
            super::item_look_fixtures::seed_main_backpack(&h, &[]).await?;
        }
        owner
            .runtime
            .lock()
            .await
            .bind_attacker_lease(
                deps.actor,
                admitted.game_session_id,
                current.current_character_lease(),
            )
            .map_err(debug)?;
        if matches!(case, Case::LostMoveReply) {
            let outcome = lost_move_reply(&owner, admitted).await;
            if outcome.is_ok() {
                let bag = h
                    .root
                    .read_character_backpack(&authority, fence.character_id)
                    .await?
                    .ok_or("backpack after replay")?;
                assert_eq!(bag.entries.len(), 1);
                assert_eq!(bag.entries[0].item.definition.production_key, COIN);
                assert_eq!(bag.entries[0].item.quantity, 1);
                let receipts: i64 =
                    sqlx::query_scalar("SELECT count(*) FROM game_item_loop_move_receipts")
                        .fetch_one(&h.pool)
                        .await?;
                assert_eq!(receipts, 1);
            }
            drop(owner);
            drop(authority);
            drop(seal);
            let cleanup = h.cleanup().await;
            outcome?;
            cleanup?;
            eprintln!("POSTGRES_CASE_COMPLETED {name}");
            return Ok(());
        }
        let (end, outcome) = if let Case::SupersededUse { steps } = case {
            superseded_use(&owner, admitted, world.base().digest(), steps).await?
        } else if matches!(case, Case::BusyBeforeStep | Case::BusyAfterStep) {
            busy_walk(
                &owner,
                admitted,
                world.base().digest(),
                matches!(case, Case::BusyAfterStep),
            )
            .await?
        } else {
            let (server, mut client) = tokio::io::duplex(1 << 20);
            let mut server = super::wire_ready_fixtures::ready_input(server, owner.root);
            let client_flow = async {
                let outcome =
                    exercise(&mut client, world.base().digest(), case, &owner, admitted).await;
                client.shutdown().await?;
                outcome
            };
            join_two(
                serve_admitted(&mut server, admitted, &owner, IDLE_LIVENESS),
                client_flow,
            )
            .await
        };
        let position = owner
            .runtime
            .lock()
            .await
            .borrow_movement_position()
            .read(deps.actor)
            .map_err(debug)?
            .position();
        if matches!(
            case,
            Case::MoveSource | Case::DeniedMove | Case::UnavailableMove
        ) {
            let bag = h
                .root
                .read_character_backpack(&authority, fence.character_id)
                .await?
                .ok_or("backpack")?;
            assert!(bag.entries.is_empty());
            let (mints, transfers): (i64, i64) = sqlx::query_as(
                "SELECT (SELECT count(*) FROM game_map_item_mint_receipts),
                        (SELECT count(*) FROM game_item_loop_move_receipts)",
            )
            .fetch_one(&h.pool)
            .await?;
            assert_eq!((mints, transfers), (0, 0));
        }
        let doors = world.facts().doors();
        let key = crate::map::view::placement_key(pos(1, 6), 1).ok_or("door placement")?;
        assert!(doors.contains(key));
        let door_revision = doors.revision(key);
        drop(owner);
        drop(authority);
        drop(seal);
        let cleanup = h.cleanup().await;
        outcome?;
        cleanup?;
        assert!(
            matches!(end, ConnectionEnd::AdmittedThenDisconnected(_)),
            "{end:?}"
        );
        assert_eq!(
            position,
            match case {
                Case::Diagonal => at(0, 5),
                Case::Cooldown | Case::BusyBeforeStep | Case::BusyAfterStep => at(1, 5),
                Case::ManualStep => at(0, 4),
                Case::MoveSource | Case::DeniedUse | Case::UnavailableUse => at(1, 4),
                Case::SupersededUse { steps } => at(1, 3 + i32::from(steps)),
                Case::DeniedMove | Case::UnavailableMove => at(1, 2),
                Case::LostMoveReply => return Err("expected a live reply case".into()),
            }
        );
        assert_eq!(
            door_revision,
            u64::from(matches!(
                case,
                Case::Diagonal | Case::Cooldown | Case::BusyBeforeStep | Case::BusyAfterStep
            ))
        );
        eprintln!("POSTGRES_CASE_COMPLETED {name}");
        Ok(())
    })
}

async fn exercise(
    client: &mut DuplexStream,
    digest: [u8; 32],
    case: Case,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult {
    let gate = &owner.states.input_gate;
    if matches!(
        case,
        Case::MoveSource | Case::DeniedMove | Case::UnavailableMove
    ) {
        return exercise_move(client, case, gate).await;
    }

    while decode_wire_envelope(&read(client).await?)?.message_type() != MessageType::SnapshotCommit
    {
    }
    send(
        client,
        1,
        COMMAND_TYPE_USE_INTENT,
        &encode_use_intent(&object(digest, pos(1, 6), 0)?).map_err(debug)?,
    )
    .await?;

    match case {
        Case::Diagonal => {
            let (payload, steps) = result(client, 1).await?;
            assert_eq!(
                decode_use_result(&payload).map_err(debug)?,
                UseDisposition::Committed
            );
            assert_eq!(steps, 0, "diagonal adjacency needs no approach step");
        }
        Case::Cooldown => {
            wait_for_step(client).await?;
            wait_for_step(client).await?;
            let pace_due = owner
                .actor_step_deadline(admitted.runtime_actor.ok_or("walking actor")?)
                .await
                .ok_or("the final walk step has a pacing deadline")?;
            let (payload, extra) = result(client, 1).await?;
            assert_eq!(
                decode_use_result(&payload).map_err(debug)?,
                UseDisposition::Committed
            );
            assert_eq!(extra, 0, "USE stops one tile from the door");
            assert!(
                tokio::time::Instant::now() >= pace_due + Duration::from_millis(400),
                "the USE retried before the 400 ms walk cooldown elapsed",
            );
        }
        Case::ManualStep => {
            wait_for_step(client).await?;
            send(client, 2, 1, &encode_step_intent(StepDirection::West)).await?;
            let (payload, extra) = result(client, 1).await?;
            assert_eq!(
                decode_use_result(&payload).map_err(debug)?,
                UseDisposition::TooFar
            );
            assert_eq!(extra, 0, "the pending USE stops before the manual step");
            let (payload, steps) = result(client, 2).await?;
            assert_eq!(
                oteryn_protocol_oteryn::world_spatial::decode_step_result(&payload)
                    .map_err(debug)?,
                oteryn_protocol_oteryn::world_spatial::StepDisposition::Moved,
            );
            assert_eq!(steps, 0, "the step result precedes its position delta");
            wait_for_step(client).await?;
        }
        Case::DeniedUse | Case::UnavailableUse => {
            wait_for_step(client).await?;
            let _blocked_gate = if matches!(case, Case::UnavailableUse) {
                Some(gate.hold_test_writer().await)
            } else {
                gate.quiesce().await;
                None
            };
            assert_use_unavailable(client).await?;
        }
        Case::MoveSource
        | Case::DeniedMove
        | Case::UnavailableMove
        | Case::LostMoveReply
        | Case::BusyBeforeStep
        | Case::BusyAfterStep
        | Case::SupersededUse { .. } => {
            return Err("expected a USE case".into());
        }
    }
    Ok(())
}

async fn wait_for_step(client: &mut DuplexStream) -> TestResult {
    loop {
        let frame = read(client).await?;
        let envelope = decode_wire_envelope(&frame)?;
        match envelope.message_type() {
            MessageType::StateDelta if decode_state_delta(envelope.payload())?.domain_id == 1 => {
                return Ok(());
            }
            MessageType::CommandResult => {
                let reply = oteryn_protocol_oteryn::decode_command_result(envelope.payload())?;
                return Err(format!("command ended before the expected step: {reply:?}").into());
            }
            _ => {}
        }
    }
}

async fn exercise_move(
    client: &mut DuplexStream,
    case: Case,
    gate: &crate::gameplay_transport::input_gate::InputGate,
) -> TestResult {
    use oteryn_protocol_oteryn::item_view::{
        COMMAND_TYPE_ITEM_MOVE_INTENT, ItemMoveDestination, ItemMoveIntent, ItemMoveOutcome,
        WorldTilePosition, decode_item_move_result_for, encode_item_move_intent_for,
    };
    let coin = coin_from_snapshot(client).await?;
    let destination = if matches!(case, Case::MoveSource) {
        ItemMoveDestination::Ground(WorldTilePosition {
            x: 7,
            y: 5,
            floor: 7,
        })
    } else {
        ItemMoveDestination::MainBackpack
    };
    let payload = encode_item_move_intent_for(
        &ItemMoveIntent {
            source: coin,
            destination,
        },
        MOVE_SELECTION,
    )
    .map_err(debug)?;
    send(client, 1, COMMAND_TYPE_ITEM_MOVE_INTENT, &payload).await?;
    wait_for_step(client).await?;
    let _blocked_gate = if matches!(case, Case::UnavailableMove) {
        Some(gate.hold_test_writer().await)
    } else {
        if matches!(case, Case::DeniedMove) {
            gate.quiesce().await;
        }
        None
    };
    let (expected, remaining) = match case {
        Case::UnavailableMove => (ItemMoveOutcome::Rejected, 0),
        Case::DeniedMove => (ItemMoveOutcome::TooFar, 0),
        Case::MoveSource => (ItemMoveOutcome::TooFar, 2),
        _ => return Err("expected a MOVE refusal case".into()),
    };
    let (payload, steps) = result(client, 1).await?;
    assert_eq!(
        decode_item_move_result_for(&payload, MOVE_SELECTION).map_err(debug)?,
        expected
    );
    assert_eq!(steps, remaining);
    Ok(())
}

const MOVE_SELECTION: oteryn_protocol_oteryn::item_view::ItemMoveSelection =
    oteryn_protocol_oteryn::item_view::ItemMoveSelection {
        world_interaction: true,
        equip_drop: false,
        container_tree: false,
        manual_sort: false,
    };

async fn coin_from_snapshot(
    client: &mut DuplexStream,
) -> TestResult<oteryn_protocol_oteryn::item_view::ItemHandle> {
    use oteryn_protocol_oteryn::decode_snapshot_chunk;
    use oteryn_protocol_oteryn::world_map::{
        MapOrigin, STATE_DOMAIN_WORLD_MAP_VIEW, decode_world_map_snapshot,
    };

    let mut coin = None;
    loop {
        let frame = read(client).await?;
        let envelope = decode_wire_envelope(&frame)?;
        match envelope.message_type() {
            MessageType::SnapshotChunk => {
                for domain in decode_snapshot_chunk(envelope.payload())?.1 {
                    if domain.domain_id == STATE_DOMAIN_WORLD_MAP_VIEW {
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
            }
            MessageType::SnapshotCommit => break,
            _ => {}
        }
    }
    coin.ok_or_else(|| "map coin handle missing from join snapshot".into())
}

async fn lost_move_reply(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult {
    use crate::gameplay_transport::connection::ControlLossResult;
    use crate::gameplay_transport::tcp_tls::{FAIL_FRAME_WRITE, write_frame};
    use oteryn_protocol_oteryn::item_view::{
        COMMAND_TYPE_ITEM_MOVE_INTENT, ItemMoveDestination, ItemMoveIntent, ItemMoveOutcome,
        decode_item_move_result_for, encode_item_move_intent_for,
    };
    use oteryn_protocol_oteryn::{
        ClientCommandValue, CommandStatus, decode_command_result, encode_client_command,
    };
    use std::io::ErrorKind;

    let (server, mut client) = tokio::io::duplex(1 << 20);
    let serve = async {
        let mut server = super::wire_ready_fixtures::ready_input(server, owner.root);
        let end = FAIL_FRAME_WRITE
            .scope(
                |frame| {
                    decode_wire_envelope(frame).is_ok_and(|envelope| {
                        envelope.message_type() == MessageType::CommandResult
                            && decode_command_result(envelope.payload()).is_ok_and(|reply| {
                                reply.command_id == 1
                                    && reply.status == CommandStatus::Accepted
                                    && decode_item_move_result_for(reply.payload, MOVE_SELECTION)
                                        .ok()
                                        == Some(ItemMoveOutcome::Moved)
                            })
                    })
                },
                serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS),
            )
            .await;
        drop(server);
        end
    };
    let drive = async move {
        let source = coin_from_snapshot(&mut client).await?;
        let payload = encode_item_move_intent_for(
            &ItemMoveIntent {
                source,
                destination: ItemMoveDestination::MainBackpack,
            },
            MOVE_SELECTION,
        )
        .map_err(debug)?;
        send(&mut client, 1, COMMAND_TYPE_ITEM_MOVE_INTENT, &payload).await?;
        for _ in 0..3 {
            wait_for_step(&mut client).await?;
        }
        loop {
            match read(&mut client).await {
                Ok(frame) => {
                    let envelope = decode_wire_envelope(&frame)?;
                    if envelope.message_type() == MessageType::CommandResult {
                        let reply = decode_command_result(envelope.payload())?;
                        return Err(format!(
                            "the original MOVE result reached the client: {reply:?}"
                        )
                        .into());
                    }
                    if envelope.message_type() == MessageType::StateDelta {
                        assert_ne!(
                            decode_state_delta(envelope.payload())?.domain_id,
                            1,
                            "MOVE walked past its source"
                        );
                    }
                }
                Err(error)
                    if error
                        .downcast_ref::<std::io::Error>()
                        .is_some_and(|io| io.kind() == ErrorKind::UnexpectedEof) =>
                {
                    break;
                }
                Err(error) => return Err(error),
            }
        }
        Ok::<_, Box<dyn std::error::Error>>(payload)
    };
    let (end, payload) = join_two(serve, drive).await;
    let payload = payload?;
    let ConnectionEnd::AdmittedThenDisconnected(lost) = end else {
        return Err(format!("lost MOVE reply ended with {end:?}").into());
    };
    assert_eq!(lost.continuity.next_command_id, 2);
    assert_eq!(
        owner
            .lose_control_for_cause(lost, Duration::ZERO, None)
            .await,
        ControlLossResult::Recorded,
    );
    let token = super::house_transfer_fixtures::RecoverySource::token(81)?;
    let resumed = super::house_transfer_fixtures::resume_same_session(
        owner,
        lost.game_session_id,
        &token,
        81,
        lost.continuity.selected_capabilities.as_slice(),
    )
    .await?;
    let generation = resumed.continuity.connection_generation;
    assert_eq!(generation, lost.continuity.connection_generation + 1);
    assert_eq!(resumed.continuity.next_command_id, 2);
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let drive = async {
        let duplicate = encode_client_command(
            generation,
            &ClientCommandValue {
                command_id: 1,
                command_type: COMMAND_TYPE_ITEM_MOVE_INTENT,
                payload: &payload,
            },
        )?;
        write_frame(&mut client, &duplicate).await?;
        let outcome = async {
            loop {
                let frame = read(&mut client).await?;
                let envelope = decode_wire_envelope(&frame)?;
                if envelope.message_type() == MessageType::CommandResult {
                    let reply = decode_command_result(envelope.payload())?;
                    assert_eq!(envelope.connection_generation(), generation);
                    assert_eq!(reply.command_id, 1);
                    assert_eq!(reply.status, CommandStatus::DuplicateReplay);
                    assert_eq!(
                        decode_item_move_result_for(reply.payload, MOVE_SELECTION)
                            .map_err(debug)?,
                        ItemMoveOutcome::Moved
                    );
                    break;
                }
                if envelope.message_type() == MessageType::StateDelta {
                    assert_ne!(
                        decode_state_delta(envelope.payload())?.domain_id,
                        1,
                        "replay must not walk again"
                    );
                }
            }
            Ok::<_, Box<dyn std::error::Error>>(())
        }
        .await;
        client.shutdown().await?;
        outcome
    };
    let (end, outcome) = join_two(
        serve_admitted(&mut server, resumed, owner, IDLE_LIVENESS),
        drive,
    )
    .await;
    outcome?;
    assert!(
        matches!(end, ConnectionEnd::AdmittedThenDisconnected(_)),
        "{end:?}"
    );
    Ok(())
}

async fn assert_use_unavailable(client: &mut DuplexStream) -> TestResult {
    use oteryn_protocol_oteryn::{CommandStatus, decode_command_result};
    loop {
        let frame = read(client).await?;
        let envelope = decode_wire_envelope(&frame)?;
        match envelope.message_type() {
            MessageType::CommandResult => {
                let reply = decode_command_result(envelope.payload())?;
                assert_eq!(reply.command_id, 1);
                assert_eq!(reply.status, CommandStatus::Rejected);
                assert_eq!(
                    decode_use_result(reply.payload).map_err(debug)?,
                    UseDisposition::Rejected,
                );
                return Ok(());
            }
            MessageType::StateDelta => {
                assert_ne!(
                    decode_state_delta(envelope.payload())?.domain_id,
                    1,
                    "the failed precondition prevents another step"
                );
            }
            _ => {}
        }
    }
}

async fn busy_walk(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    digest: [u8; 32],
    after_first: bool,
) -> TestResult<(ConnectionEnd, TestResult)> {
    use crate::durability::DurabilityRoot;
    use crate::gameplay_transport::paced_movement::STEP_PREFLIGHT_BARRIER;
    use std::sync::Arc;
    use tokio::sync::Notify;

    let barrier = Arc::new((Notify::new(), Notify::new()));
    let waiter = &Notify::new();
    let armed = &std::cell::Cell::new(false);
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let mut trade = admitted.item_fence.ok_or("character fence")?;
    trade.character_id = crate::domain::CharacterId::from_bytes(id(73)).map_err(debug)?;
    trade.game_session_id = crate::foundation::GameSessionId::decode(&id(84)).map_err(debug)?;
    let actor = admitted.runtime_actor.ok_or("walking actor")?;
    let server_barrier = Arc::clone(&barrier);
    let serve = DurabilityRoot::with_holder_owner(async {
        let mut serving = std::pin::pin!(STEP_PREFLIGHT_BARRIER.scope(
            server_barrier,
            serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS),
        ));
        std::future::poll_fn(|context| {
            let status = std::future::Future::poll(serving.as_mut(), context);
            if armed.get() && owner.root.has_holder_waiter() {
                waiter.notify_one();
            }
            status
        })
        .await
    });
    let drive = DurabilityRoot::with_holder_owner(async move {
        let outcome = async {
            while decode_wire_envelope(&read(&mut client).await?)?.message_type()
                != MessageType::SnapshotCommit
            {}
            send(
                &mut client,
                1,
                COMMAND_TYPE_USE_INTENT,
                &encode_use_intent(&object(digest, pos(1, 6), 0)?).map_err(debug)?,
            )
            .await?;
            for index in 0..2 {
                tokio::time::timeout(Duration::from_secs(5), barrier.0.notified()).await?;
                if index == usize::from(after_first) {
                    let pass = owner.root.issue_ready_semantic_pass().await?;
                    let binding = owner.runtime.lock().await.binding();
                    owner
                        .states
                        .player_trades
                        .retain_test_request(binding, trade)?;
                    armed.set(true);
                    barrier.1.notify_one();
                    let waiting =
                        tokio::time::timeout(Duration::from_secs(1), waiter.notified()).await;
                    armed.set(false);
                    let position = owner
                        .runtime
                        .lock()
                        .await
                        .borrow_movement_position()
                        .read(actor)
                        .map_err(debug)?
                        .position();
                    owner
                        .states
                        .player_trades
                        .remove_test_request(trade.game_session_id)?;
                    pass.run(|_, _| Box::pin(async { Ok(()) })).await?;
                    waiting?;
                    assert_eq!(position, at(1, if after_first { 4 } else { 3 }));
                } else {
                    barrier.1.notify_one();
                }
                wait_for_step(&mut client).await?;
            }
            let (payload, steps) = result(&mut client, 1).await?;
            assert_eq!(
                decode_use_result(&payload).map_err(debug)?,
                UseDisposition::Committed
            );
            assert_eq!(steps, 0, "the retry must not repeat either step");
            Ok::<_, Box<dyn std::error::Error>>(())
        }
        .await;
        client.shutdown().await?;
        outcome
    });
    Ok(tokio::time::timeout(Duration::from_secs(25), join_two(serve, drive)).await?)
}

async fn superseded_use(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    digest: [u8; 32],
    steps_before_replacement: u8,
) -> TestResult<(ConnectionEnd, TestResult)> {
    let (server, mut client) = tokio::io::duplex(1 << 20);
    let mut server = super::wire_ready_fixtures::ready_input(server, owner.root);
    let serve = async {
        let end = serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS).await;
        drop(server);
        end
    };
    let drive = async move {
        while decode_wire_envelope(&read(&mut client).await?)?.message_type()
            != MessageType::SnapshotCommit
        {}
        send(
            &mut client,
            1,
            COMMAND_TYPE_USE_INTENT,
            &encode_use_intent(&object(digest, pos(1, 6), 0)?).map_err(debug)?,
        )
        .await?;
        for _ in 0..steps_before_replacement {
            wait_for_step(&mut client).await?;
        }
        let actor = admitted.runtime_actor.ok_or("walking actor")?;
        assert!(owner.command_controller_current(admitted).await);
        // Publish the successor through the same runtime owner as resume, while
        // the original transport is still executing its pending command.
        owner
            .states
            .spell_states
            .lock()
            .await
            .replace_cooldown_transport(
                actor,
                admitted.game_session_id,
                admitted.continuity.connection_generation + 1,
            );
        assert!(!owner.command_controller_current(admitted).await);
        let (payload, steps) = result(&mut client, 1).await?;
        assert_eq!(
            decode_use_result(&payload).map_err(debug)?,
            UseDisposition::TooFar,
        );
        assert_eq!(steps, 0, "the old transport must not advance");
        client.shutdown().await?;
        Ok(())
    };
    Ok(tokio::time::timeout(Duration::from_secs(25), join_two(serve, drive)).await?)
}
