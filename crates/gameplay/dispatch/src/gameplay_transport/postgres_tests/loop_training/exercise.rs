use super::super::kill_reward_e2e_fixtures::scenario_thread;
use super::*;
const STATUE_KEY: &str = "oteryn:item.tibia.i16198";
use crate::content::channel_content_pin::ChannelContentPin;
use crate::foundation::{ChannelRuntimeV1, MovementLocalPosition};
use crate::gameplay_transport::{
    capabilities::SelectedCapabilities,
    connection::{AdmittedSession, FreshAdmissionAuthority, UseCommand},
    item_view::{ItemKey, ItemViewContinuity, SessionItemView},
};
use oteryn_gameplay_foundation::scheduled_events::{Schedule, test_clock};
use oteryn_protocol_oteryn::loop_training::*;
use std::time::Duration;

fn field(out: &mut Vec<u8>, key: u8, mut value: u64) {
    out.push(key);
    while value >= 128 {
        out.push((value as u8 & 127) | 128);
        value >>= 7;
    }
    out.push(value as u8);
}

fn double_skill_event() -> Result<test_clock::Guard, Box<dyn std::error::Error>> {
    let schedule = Schedule::parse(
        r#"{"events":[{"name":"double skill","startdate":"01/01/2000","enddate":"12/31/2099","ingame":{"skillrate":200}}]}"#,
    )
    .map_err(debug)?;
    Ok(test_clock::set(schedule, 1_893_456_000))
}

#[test]
fn exercise_paid_charge_relevels_historical_mana_postgres() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::super::kill_reward_e2e_fixtures::scenario_thread::run("legacy-mana-exercise", || {
        scenario(ExerciseCase::LegacyMana, None)
    })
}

#[test]
fn exercise_dummy_projects_at_the_runtime_floor_before_start() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    scenario(ExerciseCase::Projection, Some(admin))
}

#[test]
fn loop_training_postgres_exercise_real_wire_atomic_stop_replay_fence_and_reload() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    scenario(ExerciseCase::AtomicStop, Some(admin))
}

#[test]
fn loop_training_postgres_exercise_stop_banks_both_rates_at_server_save() -> TestResult {
    scenario(ExerciseCase::SplitBoundary, None)
}

#[test]
fn loop_training_postgres_exercise_stop_banks_due_ticks_after_level_up() -> TestResult {
    run_exercise_regression(ExerciseCase::BusyLevelStop)
}

#[test]
fn loop_training_postgres_exercise_staff_release_retries_busy_second_batch() -> TestResult {
    run_exercise_regression(ExerciseCase::BusySplitRelease)
}

#[test]
fn loop_training_postgres_exercise_wire_stop_refuses_busy_second_batch() -> TestResult {
    run_exercise_regression(ExerciseCase::BusySplitStop)
}

#[test]
fn loop_training_postgres_exercise_wire_turn_refuses_busy_first_batch() -> TestResult {
    run_exercise_regression(ExerciseCase::BusySplitTurn)
}

#[test]
fn loop_training_postgres_exercise_rate_readback_leaves_runtime_available() -> TestResult {
    run_exercise_regression(ExerciseCase::PeriodicBoundary)
}

#[test]
fn loop_training_postgres_exercise_cancelled_checkpoint_readback_retains_run() -> TestResult {
    run_exercise_regression(ExerciseCase::CancelledReadback)
}

#[test]
fn loop_training_postgres_exercise_shutdown_flushes_an_exercise_only_tick() -> TestResult {
    run_exercise_regression(ExerciseCase::Shutdown)
}

fn run_exercise_regression(case: ExerciseCase) -> TestResult {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || scenario(case, None).map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "exercise regression PG panic")??;
    Ok(())
}

#[test]
fn loop_training_postgres_exercise_terminal_readback_never_rebases_live_state() -> TestResult {
    scenario(ExerciseCase::TerminalReadback, None)
}

#[test]
fn loop_training_postgres_node_boot_offline_settlement_and_replay() -> TestResult {
    scenario(ExerciseCase::NodeBoot, None)
}

#[test]
fn exercise_second_start_refuses_and_preserves_first_run_and_dummy() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    let started = std::time::Instant::now();
    let result = scenario(ExerciseCase::SecondStart, Some(admin));
    eprintln!(
        "POSTGRES_CASE_COMPLETED exercise_second_start_refuses_and_preserves_first_run_and_dummy duration={:?} success={}",
        started.elapsed(),
        result.is_ok()
    );
    result
}

#[test]
fn loop_training_postgres_statue_logout_checks_player_tile_and_pinned_map() -> TestResult {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            for (flags, expected) in [([1, 1], 3), ([1, 9], 3), ([9, 1], 4)] {
                statue_scenario(flags, expected, None, false).map_err(|error| error.to_string())?;
            }
            Ok::<_, String>(())
        })?
        .join()
        .map_err(|_| "statue logout PG panic")??;
    Ok(())
}

#[test]
fn offline_training_skill_comparison_and_choice_postgres_real_dispatch() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    drop(admin);
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| statue_scenario([1, 1], 3, Some(1), false).map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "offline training choice PG panic")??;
    Ok(())
}

#[test]
fn offline_training_postgres_uses_the_published_statue_handle() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    drop(admin);
    std::thread::Builder::new()
        .stack_size(128 << 20)
        .spawn(|| statue_scenario([1, 1], 3, None, true).map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "published statue PG panic")??;
    Ok(())
}

fn statue_scenario(
    flags: [u32; 2],
    expected: u8,
    choice: Option<u8>,
    published: bool,
) -> TestResult {
    run(async |admin| {
        let h = Harness::create_with_admission_seed(admin, "nologout_statue", true, false).await?;
        eprintln!("POSTGRES_STARTED statue logout {flags:?}");
        prepare_current_session(&h).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let mut deps = Dependencies::new()?;
        let (controller, pin) =
            super::super::death_ml_loss_composed_fixtures::production_generation_with_pin(
                deps.admitted.world_id,
                "content-1",
            )?;
        let active = controller.active().ok_or("active")?;
        let index = active
            .native_gameplay()
            .and_then(|native| native.item_index())
            .ok_or("items")?;
        let world = super::world::training_world(index, deps.admitted, flags, 0, STATUE_KEY)?;
        let cells = world
            .movement_cells(deps.room.movement_cells())
            .map_err(debug)?;
        let mut runtime = ChannelRuntimeV1::from_committed_assignment(
            deps.admitted.world_id,
            deps.admitted.channel_id,
            crate::foundation::NodeId::decode(&id(1)).map_err(debug)?,
            1,
            1,
            1,
            "runtime-scope-assignment:1",
            2,
            ChannelContentPin::from_activation(
                deps.admitted.world_id,
                1,
                active.identity().server_artifact_digest(),
                active.identity().client_artifact_digest(),
                pin.frame_binding().digest(),
                world.map_revision_digest(),
                (1, 0, 7),
            ),
        )
        .map_err(debug)?;
        // Bundle cells inherit the entry generation; the actor's map pin is independent.
        assert_ne!(
            cells.scope().generation_digest,
            runtime.content_pin().server_artifact_digest()
        );
        let reservation = runtime
            .reserve_fresh_session(deps.admitted.game_session_id)
            .map_err(debug)?;
        deps.actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
        runtime
            .initialize_pinned_test_position(
                deps.actor,
                MovementLocalPosition {
                    x: 1,
                    y: 0,
                    floor: 7,
                },
            )
            .map_err(debug)?;
        deps.runtime = tokio::sync::Mutex::new(runtime);
        let mut owner = deps.owner(&h, &authority);
        owner.active_generation = Some(active);
        owner.movement_cells = (&cells).into();
        deps.initialize(&owner).await;
        let mut rates = TrainingRates::from_json(include_bytes!(
            "../../../../../../../rulesets/training/crystal-201189f-v1.json"
        ))
        .map_err(debug)?;
        rates.enabled = true;
        std::sync::Arc::get_mut(&mut owner.states)
            .expect("W02: isolated fixture state")
            .training
            .config = Some(Arc::new(rates));
        let mut admitted = deps.admitted;
        admitted.runtime_actor = Some(deps.actor);
        admitted.first_entry = FirstEntryOutcome::Positioned;
        let current =
            crate::durability::fresh_admission::FreshAdmissionStore::from_root(h.root.clone())
                .current_session(admitted.game_session_id)
                .await?;
        admitted.item_fence = crate::gameplay_transport::item_fence_of(current);
        deps.bind_lease(admitted.item_fence.ok_or("item fence")?).await?;
        owner.admit_loop_training(&mut admitted).await;
        assert_eq!(admitted.first_entry, FirstEntryOutcome::Positioned);
        admitted.continuity.selected_capabilities =
            SelectedCapabilities::select(owner.offered_capabilities(), &[4, 6, 18, 21, 54])
                .ok_or("selection")?;
        let command = UseCommand {
            game_session_id: admitted.game_session_id,
            command_id: 1,
            item_fence: admitted.item_fence,
        };
        let (consumer, clock, activation, _) =
            crate::gameplay_transport::spell_premium_coordinator::purchase_fixture::current(id(40));
        h.root
            .latch_premium_activation(
                &activation.activation_id,
                activation.switch_over_us,
                activation.switch_over_us + 60_000_000,
            )
            .await
            .map_err(debug)?;
        let premium =
            crate::gameplay_transport::spell_premium_coordinator::SpellPremiumCoordinator::new(
                consumer,
                Some(clock),
                Some(activation),
                Some(h.root.clone()),
            );
        owner.premium_coordinator = Some(&premium);

        let statue = |digest| -> TestResult<ItemKey> {
            Ok(ItemKey::MapBase {
                bundle_digest: digest,
                placement_key: crate::map::view::placement_key(
                    crate::map::overlay::TilePos {
                        x: 2,
                        y: 0,
                        floor: -7,
                    },
                    1,
                )
                .ok_or("statue")?,
                reset_epoch: 0,
            })
        };
        let mut items = SessionItemView::resume(ItemViewContinuity::default()).with_map_view();
        let payload = |items: &mut SessionItemView, target| -> TestResult<Vec<u8>> {
            let handle = items
                .map_view(&[target], |table| {
                    table
                        .handle(&target)
                        .ok_or(crate::gameplay_transport::item_view::ItemViewError::LimitExceeded)
                })
                .map_err(debug)?;
            let mut bytes = Vec::new();
            field(&mut bytes, 8, handle.get());
            Ok(bytes)
        };
        // A different map with clear player flags still cannot authorize statue logout.
        let wrong_world = super::world::training_world(index, admitted, [1, 17], 0, STATUE_KEY)?;
        let wrong_cells = wrong_world
            .movement_cells(deps.room.movement_cells())
            .map_err(debug)?;
        owner.movement_cells = (&wrong_cells).into();
        let wrong_payload = payload(&mut items, statue(wrong_world.base().digest())?)?;
        let refused = crate::gameplay_transport::loop_training::wire::dispatch(
            &owner,
            admitted,
            command,
            COMMAND_TYPE_OFFLINE_TRAINING,
            &wrong_payload,
            Some(&items),
        )
        .await
        .ok_or("mismatched map refusal")?;
        assert_eq!(refused.disposition, 4);
        let still_active: (i16, i64) = sqlx::query_as(
            "SELECT session_state,(SELECT count(*) FROM game_character_training_markers WHERE cause='logout') FROM game_durability_reconnect_sessions WHERE game_session_id=encode($1,'hex')::uuid"
        ).bind(admitted.game_session_id.as_bytes().as_slice()).fetch_one(&h.pool).await?;
        assert_eq!(still_active, (2, 0));

        owner.movement_cells = (&cells).into();
        owner.clock_origin -= Duration::from_secs(1);
        if published {
            let statue_ref = index
                .definition_ref("Item", STATUE_KEY, "definition-r1")
                .ok_or("statue reference")?;
            exercise_published_statue(&owner, admitted, statue_ref).await?;
            let skill = owner
                .states
                .training
                .config
                .as_ref()
                .and_then(|rates| rates.statues.get(STATUE_KEY))
                .ok_or("configured statue skill")?;
            assert_eq!(
                statue_logout_state(&h, admitted).await?,
                (3, 1, i16::try_from(*skill)?)
            );
            drop(owner);
            drop(authority);
            drop(seal);
            return h.cleanup().await;
        }
        let (kind, bytes) = if let Some(choice) = choice {
            use super::super::cyclopedia_fixtures::support::exchange;
            use oteryn_protocol_oteryn::CommandStatus;
            let (status, legacy) = exchange(&owner, &mut admitted, 1, 6369, &[]).await?;
            assert_eq!((status, legacy), (CommandStatus::Rejected, vec![]));
            admitted.continuity.selected_capabilities = SelectedCapabilities::select(
                owner.offered_capabilities(),
                &[4, 6, 18, 21, 54, 604],
            )
            .ok_or("offline choice selection")?;
            let (status, comparison) = exchange(&owner, &mut admitted, 2, 6369, &[]).await?;
            assert_eq!(status, CommandStatus::Accepted);
            assert_eq!(
                comparison,
                [0, 0, 10, 0, 10, 0, 10, 0, 10, 0, 10, 0, 208, 2],
                "magic level, five weapon skills in ID order, and the 720-minute pool",
            );
            let malformed = crate::gameplay_transport::loop_training::wire::dispatch(
                &owner,
                admitted,
                command,
                6370,
                &[6],
                None,
            )
            .await
            .ok_or("invalid skill refusal")?;
            assert_eq!(malformed, TrainingResult::REFUSED);
            let mut obsolete = admitted;
            obsolete.continuity.connection_generation += 1;
            let stale = crate::gameplay_transport::loop_training::wire::dispatch(
                &owner,
                obsolete,
                command,
                6370,
                &[choice],
                None,
            )
            .await
            .ok_or("stale generation refusal")?;
            assert_eq!(stale, TrainingResult::REFUSED);
            let selected_logout_count: i64 = sqlx::query_scalar(
                "SELECT count(*) FROM game_character_training_markers WHERE cause='logout'",
            )
            .fetch_one(&h.pool)
            .await?;
            assert_eq!(
                selected_logout_count, 0,
                "a refusal never writes the skill marker"
            );
            (6370, vec![choice])
        } else {
            (
                COMMAND_TYPE_OFFLINE_TRAINING,
                payload(&mut items, statue(world.base().digest())?)?,
            )
        };
        let result = crate::gameplay_transport::loop_training::wire::dispatch(
            &owner,
            admitted,
            UseCommand {
                command_id: 2,
                ..command
            },
            kind,
            &bytes,
            Some(&items),
        )
        .await
        .ok_or("statue logout")?;
        assert_eq!(
            result.disposition, expected,
            "player/statue flags {flags:?}"
        );
        let state = statue_logout_state(&h, admitted).await?;
        if expected == 3 {
            assert_eq!(state, (3, 1, choice.map_or(3, i16::from)));
            assert_eq!(result.pool_seconds, 43200);
        } else {
            assert_eq!(state, (2, 0, -1));
            assert!(
                owner
                    .runtime
                    .lock()
                    .await
                    .player_control_facts(deps.actor, admitted.game_session_id)
                    .is_ok()
            );
        }
        drop(owner);
        drop(authority);
        drop(seal);
        h.cleanup().await
    })
}

async fn statue_logout_state(
    harness: &Harness,
    admitted: crate::gameplay_transport::connection::AdmittedSession,
) -> TestResult<(i16, i64, i16)> {
    Ok(sqlx::query_as(
        "SELECT session_state,(SELECT count(*) FROM game_character_training_markers WHERE cause='logout'),(SELECT offline_skill FROM game_character_build_state) FROM game_durability_reconnect_sessions WHERE game_session_id=encode($1,'hex')::uuid"
    ).bind(admitted.game_session_id.as_bytes().as_slice()).fetch_one(&harness.pool).await?)
}

async fn exercise_published_statue(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    admitted: crate::gameplay_transport::connection::AdmittedSession,
    statue_ref: std::num::NonZeroU32,
) -> TestResult {
    use crate::gameplay_transport::connection::{ConnectionEnd, IDLE_LIVENESS, serve_admitted};
    use oteryn_protocol_oteryn::world_map::{
        MapDefinition, MapOrigin, STATE_DOMAIN_WORLD_MAP_VIEW, decode_world_map_snapshot,
    };
    use oteryn_protocol_oteryn::{
        ClientCommandValue, CommandStatus, MessageType, decode_command_result,
        decode_snapshot_chunk, decode_wire_envelope, encode_client_command,
    };
    use tokio::io::AsyncWriteExt;

    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let serving = async {
        let end = serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS).await;
        drop(server);
        Ok::<_, Box<dyn std::error::Error>>(end)
    };
    let driving = async move {
        let mut statue_handle = None;
        loop {
            let raw = super::super::item_look_fixtures::read_frame(&mut client).await?;
            let frame = decode_wire_envelope(&raw)?;
            if frame.message_type() == MessageType::SnapshotChunk {
                let (_, domains) = decode_snapshot_chunk(frame.payload())?;
                for domain in domains
                    .into_iter()
                    .filter(|domain| domain.domain_id == STATE_DOMAIN_WORLD_MAP_VIEW)
                {
                    let snapshot = decode_world_map_snapshot(domain.payload).map_err(debug)?;
                    for item in snapshot.tiles.iter().flat_map(|tile| &tile.items) {
                        if item.definition == MapDefinition::Item(statue_ref) {
                            let MapOrigin::Handle(handle) = item.origin else {
                                return Err("authored statue must have a live map handle".into());
                            };
                            statue_handle = Some(handle);
                        }
                    }
                }
            }
            if frame.message_type() == MessageType::SnapshotCommit {
                break;
            }
        }
        let handle = statue_handle.ok_or("authored statue missing from map snapshot")?;
        let mut payload = Vec::new();
        field(&mut payload, 8, handle.get());
        let command_id = admitted.continuity.next_command_id;
        let bytes = encode_client_command(
            admitted.continuity.connection_generation,
            &ClientCommandValue {
                command_id,
                command_type: COMMAND_TYPE_OFFLINE_TRAINING,
                payload: &payload,
            },
        )?;
        client.write_u32(u32::try_from(bytes.len())?).await?;
        client.write_all(&bytes).await?;
        loop {
            let raw = super::super::item_look_fixtures::read_frame(&mut client).await?;
            let frame = decode_wire_envelope(&raw)?;
            if frame.message_type() == MessageType::CommandResult {
                let result = decode_command_result(frame.payload())?;
                assert_eq!(result.command_id, command_id);
                assert_eq!(result.status, CommandStatus::Accepted);
                assert!(
                    result.payload.starts_with(&[8, 3]),
                    "command 66 must start training"
                );
                return Ok(());
            }
        }
    };
    let (end, ()) = tokio::time::timeout(Duration::from_secs(30), async {
        tokio::select! {
            result = async { tokio::try_join!(serving, driving) } => result,
            maintenance = super::super::item_craft_fixtures::maintain_ready(owner) => {
                maintenance?;
                Err("database fixture maintenance ended".into())
            }
        }
    })
    .await??;
    assert!(
        matches!(end, ConnectionEnd::AdmittedThenLoggedOut(_)),
        "{end:?}"
    );
    Ok(())
}

#[derive(Clone, Copy)]
enum ExerciseCase {
    AtomicStop,
    LegacyMana,
    BusySplitRelease,
    BusySplitStop,
    BusySplitTurn,
    NodeBoot,
    PeriodicBoundary,
    CancelledReadback,
    Projection,
    SecondStart,
    Shutdown,
    SplitBoundary,
    BusyLevelStop,
    TerminalReadback,
}

/// A cadence checkpoint across the rate boundary rereads the session after its
/// commit. While that read waits on SQL, the channel runtime and spell states
/// stay available to other commands.
async fn periodic_boundary_readback(
    h: &Harness,
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    actor: crate::foundation::ExactActorRef,
    admitted: crate::gameplay_transport::connection::AdmittedSession,
    schedule: &Schedule,
    edge: i64,
    cancel_readback: bool,
) -> TestResult {
    use crate::gameplay_transport::loop_training::EXERCISE_READBACK_BARRIER;
    use std::sync::atomic::Ordering::Relaxed;

    let session = admitted.game_session_id;
    let clock = &owner.states.test_owner_time;
    let receipts = || {
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM game_character_exercise_receipts")
            .fetch_one(&h.pool)
    };
    {
        let _event = test_clock::set(schedule.clone(), edge - 1);
        clock.fetch_add(2_000_000, Relaxed);
        assert!(owner.training_before_save(actor, session, false).await);
        assert_eq!(receipts().await?, 0, "the old-rate charge is still unbanked");
    }
    let _event = test_clock::set(schedule.clone(), edge + 1);
    clock.fetch_add(2_000_000, Relaxed);
    let barrier = Arc::new((tokio::sync::Notify::new(), tokio::sync::Notify::new()));
    let mut saving = Box::pin(EXERCISE_READBACK_BARRIER.scope(
        Arc::clone(&barrier),
        owner.training_before_save(actor, session, false),
    ));
    tokio::select! {
        result = tokio::time::timeout(Duration::from_secs(15), barrier.0.notified()) => result?,
        saved = saving.as_mut() => {
            return Err(format!("cadence skipped the rate checkpoint: {saved}").into());
        }
    }

    if cancel_readback {
        drop(saving);
        assert_eq!(owner.idle_training(admitted).await, Some(true));
        let committed = receipts().await?;
        assert_eq!(
            committed, 1,
            "the cancelled readback follows a committed checkpoint"
        );
        assert!(owner.training_before_save(actor, session, false).await);
        assert_eq!(
            receipts().await?,
            committed,
            "reconciliation must not duplicate the charge"
        );
        return Ok(());
    }

    // The rate checkpoint has committed. Make only its live readback unavailable:
    // the pass must fail without holding the Channel runtime or the spell states,
    // and keep the committed receipt for the next pass instead of charging again.
    let held = crate::gameplay_transport::fixture_checkout(owner.root.checkout_semantic_pass())?;
    let runtime_available = owner.runtime.try_lock().is_ok();
    let spell_states_available = owner.states.spell_states.try_lock().is_ok();
    barrier.1.notify_one();
    let saved = tokio::time::timeout(Duration::from_secs(15), async {
        loop {
            tokio::select! {
                saved = saving.as_mut() => break saved,
                () = barrier.0.notified() => barrier.1.notify_one(),
            }
        }
    })
    .await?;
    assert!(!saved, "a busy rate-boundary readback must retain its known receipt");
    assert!(runtime_available, "durable exercise readback held the channel runtime");
    assert!(spell_states_available, "durable exercise readback held the spell states");
    held.run(|_, _| Box::pin(async { Ok(()) })).await?;
    let committed = receipts().await?;
    assert!(committed > 0, "the rate checkpoint committed");
    assert!(
        owner.training_before_save(actor, session, false).await,
        "cadence reconciles the retained receipt once the readback is available"
    );
    assert_eq!(receipts().await?, committed, "the retained receipt is not charged twice");
    Ok(())
}

async fn assert_dummy_refuses_move(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    actor: crate::foundation::ExactActorRef,
    command: UseCommand,
    dummy: oteryn_protocol_oteryn::item_view::ItemHandle,
    items: &mut SessionItemView,
) -> TestResult {
    use crate::gameplay_transport::item_move::{ItemMoveStep, item_move};
    use oteryn_protocol_oteryn::item_view::{
        ItemMoveDestination, ItemMoveIntent, ItemMoveOutcome, ItemMoveSelection,
        encode_item_move_intent_for,
    };

    let selection = ItemMoveSelection::default();
    let payload = encode_item_move_intent_for(
        &ItemMoveIntent {
            source: dummy,
            destination: ItemMoveDestination::MainBackpack,
        },
        selection,
    )
    .map_err(debug)?;
    assert_eq!(
        item_move(
            owner,
            actor,
            UseCommand {
                command_id: 20,
                ..command
            },
            &payload,
            selection,
            false,
            items,
        )
        .await,
        ItemMoveStep::Result(ItemMoveOutcome::Stale, Vec::new())
    );
    Ok(())
}

const EXERCISE_TIMING_TRACE: [u8; 16] = [0x55; 16];
async fn with_busy_commit<F: std::future::Future>(
    root: &crate::durability::DurabilityRoot,
    batch: u32,
    release_before_reply: bool,
    work: F,
) -> TestResult<F::Output> {
    use crate::gameplay_transport::loop_training::{EXERCISE_COMMIT_BARRIER, ExerciseCommitBarrier};
    let barrier = Arc::new(ExerciseCommitBarrier {
        reached: tokio::sync::Notify::new(),
        resume: tokio::sync::Notify::new(),
        release_before_reply,
    });
    let scope = (std::cell::Cell::new(batch), Arc::clone(&barrier));
    let mut work = std::pin::pin!(EXERCISE_COMMIT_BARRIER.scope(scope, work));
    tokio::select! {
        result = tokio::time::timeout(Duration::from_secs(15), barrier.reached.notified()) => result?,
        _ = work.as_mut() => return Err(format!("exercise ended before batch {batch}").into()),
    }
    let held = root.issue_ready_semantic_pass().await?;
    barrier.resume.notify_one();
    if release_before_reply {
        // Let the holder become available before the release tries its next write.
        tokio::select! {
            result = tokio::time::timeout(Duration::from_secs(15), barrier.reached.notified()) => result?,
            _ = work.as_mut() => return Err(format!("exercise batch {batch} did not contend").into()),
        }
        held.run(|_, _| Box::pin(async { Ok(()) })).await?;
        barrier.resume.notify_one();
        return Ok(tokio::time::timeout(Duration::from_secs(15), work).await?);
    }
    let result = tokio::time::timeout(Duration::from_secs(15), work).await;
    held.run(|_, _| Box::pin(async { Ok(()) })).await?;
    Ok(result?)
}

async fn exercise_command_reply(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    admitted: crate::gameplay_transport::connection::AdmittedSession,
    kind: u32,
    payload: &[u8],
) -> TestResult<(oteryn_protocol_oteryn::CommandStatus, Vec<u8>)> {
    use crate::gameplay_transport::connection::{IDLE_LIVENESS, serve_admitted};
    use crate::gameplay_transport::tcp_tls::{read_frame, write_frame};
    use oteryn_protocol_oteryn::{
        ClientCommandValue, MessageType, decode_command_result, decode_wire_envelope,
        encode_client_command,
    };

    let (mut server, mut client) = tokio::io::duplex(1024);
    let reply = async {
        loop {
            let frame = read_frame(&mut client).await?;
            if decode_wire_envelope(&frame)?.message_type() == MessageType::SnapshotCommit {
                break;
            }
        }
        let command_id = admitted.continuity.next_command_id;
        let bytes = encode_client_command(
            admitted.continuity.connection_generation,
            &ClientCommandValue { command_id, command_type: kind, payload },
        )?;
        write_frame(&mut client, &bytes).await?;
        loop {
            let frame = read_frame(&mut client).await?;
            let envelope = decode_wire_envelope(&frame)?;
            if envelope.message_type() == MessageType::CommandResult {
                let result = decode_command_result(envelope.payload())?;
                assert_eq!(result.command_id, command_id);
                return Ok((result.status, result.payload.to_vec()));
            }
        }
    };
    // Capture the reply before connection teardown can wait for the held pass.
    tokio::select! {
        result = reply => result,
        end = serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS) =>
            Err(format!("exercise command ended before its reply: {end:?}").into()),
    }
}

fn scenario(case: ExerciseCase, admin: Option<String>) -> TestResult {
    scenario_thread::run_with_stack(
        "loop-training-exercise",
        scenario_thread::LARGE_STACK_BYTES,
        move || {
            if !matches!(case, ExerciseCase::SecondStart) {
                return exercise_scenario(case, admin);
            }
            let mut result = Ok(());
            let lines = oteryn_error_codes::capture(|| {
                result = exercise_scenario(case, admin);
            });
            result?;
            let timing: Vec<_> = lines
                .iter()
                .filter(|line| line.contains("event=exercise_training_timing "))
                .collect();
            let trace = crate::gameplay_transport::format_connection_trace(EXERCISE_TIMING_TRACE);
            assert!(
                timing
                    .iter()
                    .all(|line| line.contains(&format!("trace={trace}")))
            );
            let start = timing
                .iter()
                .find(|line| line.contains("stage=start command_id=1 "))
                .ok_or("missing exercise start")?;
            let charge = timing
                .iter()
                .find(|line| line.contains("stage=charge command_id=1 "))
                .ok_or("missing charge")?;
            let time = |line: &str, key: &str| {
                line.split_whitespace()
                    .filter_map(|part| part.split_once('='))
                    .find(|(name, _)| *name == key)
                    .and_then(|(_, v)| v.parse::<u64>().ok())
                    .ok_or("missing owner time")
            };
            let due = time(start, "owner_us")? + 2_000_000;
            assert_eq!(time(start, "due_owner_us")?, due);
            assert_eq!(time(charge, "due_owner_us")?, due);
            assert!(time(charge, "owner_us")? >= due);
            assert!(charge.contains("charges=499"));
            assert!(
                timing
                    .iter()
                    .any(|line| line.contains("stage=reuse_running command_id=2 "))
            );
            Ok(())
        },
    )
}

// Keep the production command future out of the exercise coroutine and construct
// it in a separate frame, including when a barrier or join wraps the command.
#[inline(never)]
fn boxed_training_command<'a>(
    authority: &'a impl FreshAdmissionAuthority,
    admitted: AdmittedSession,
    command: UseCommand,
    kind: u32,
    payload: &'a [u8],
    items: Option<&'a SessionItemView>,
) -> std::pin::Pin<Box<impl std::future::Future<Output = Option<TrainingResult>> + 'a>> {
    Box::pin(crate::gameplay_transport::loop_training::wire::dispatch(
        authority, admitted, command, kind, payload, items,
    ))
}

fn exercise_scenario(case: ExerciseCase, admin: Option<String>) -> TestResult {
    run(async |configured_admin| {
        let _neutral = test_clock::set(Schedule::parse(r#"{"events":[]}"#).map_err(debug)?, 0);
        let admin = admin.unwrap_or(configured_admin);
        let node_boot = matches!(case, ExerciseCase::NodeBoot);
        let legacy_mana = matches!(case, ExerciseCase::LegacyMana);
        let terminal_readback = matches!(case, ExerciseCase::TerminalReadback);
        let second_start = matches!(case, ExerciseCase::SecondStart);
        let level_boundary = matches!(case, ExerciseCase::BusyLevelStop);
        let split_boundary = matches!(
            case,
            ExerciseCase::SplitBoundary
                | ExerciseCase::BusyLevelStop
                | ExerciseCase::BusySplitRelease
                | ExerciseCase::BusySplitStop
                | ExerciseCase::BusySplitTurn
        );
        let tag = match case {
            ExerciseCase::LegacyMana => "exercise_legacy_mana",
            ExerciseCase::BusySplitRelease => "exercise_busy_split_release",
            ExerciseCase::BusySplitStop => "exercise_busy_split_stop",
            ExerciseCase::BusyLevelStop => "exercise_busy_level_stop",
            ExerciseCase::BusySplitTurn => "exercise_busy_split_turn",
            ExerciseCase::Shutdown => "exercise_shutdown",
            ExerciseCase::TerminalReadback => "loop_training_terminal_readback",
            ExerciseCase::SecondStart => "exercise_second_start",
            ExerciseCase::SplitBoundary => "exercise_split_boundary",
            ExerciseCase::PeriodicBoundary => "exercise_periodic_boundary",
            ExerciseCase::CancelledReadback => "exercise_cancelled_readback",
            _ => "loop_training_exercise",
        };
        let h = Harness::create_with_admission_seed(admin, tag, !node_boot, false).await?;
        eprintln!("POSTGRES_STARTED LOOP-TRAIN-1 exercise");
        // Use the actual node-boot interpretation, including its content revision. Do not
        // rebind the production training formula to the fixture's usual content-1.
        let interpretation =
            include_str!("../../../../../../../tools/qualification/node_boot/run.sh")
                .lines()
                .find_map(|line| {
                    line.strip_prefix("readonly INTERPRETATION=(")?
                        .strip_suffix(')')
                })
                .ok_or("node-boot interpretation")?;
        let revisions: Vec<_> = if node_boot {
            interpretation.split_whitespace().collect()
        } else {
            vec!["profile-1", "ruleset-1", "content-1", "starter-1"]
        };
        assert_eq!(revisions.len(), 4);
        // Replace only the fresh admin fixture root, before admission or progression exists.
        if node_boot {
            h.root
                .configure_character_interpretation(
                    revisions[0],
                    revisions[1],
                    revisions[2],
                    revisions[3],
                )
                .await
                .map_err(|e| format!("node-boot interpretation: {e:?}"))?;
            let mut tx = h.pool.begin().await?;
            sqlx::query("SET LOCAL session_replication_role=replica")
                .execute(&mut *tx)
                .await?;
            sqlx::query("UPDATE game_character_roots SET profile_revision=$1,ruleset_revision=$2,content_revision=$3,starter_template_revision=$4 WHERE character_id=encode($5,'hex')::uuid")
            .bind(revisions[0]).bind(revisions[1]).bind(revisions[2]).bind(revisions[3])
            .bind(id(41).as_slice()).execute(&mut *tx).await?;
            // Keep the historical fixture's creation proof consistent with its root;
            // open_character_authority below still performs the full recovery checks.
            sqlx::query("UPDATE game_character_operation_receipts o SET command_binding=decode('02','hex') \
                || uuid_send(o.issuer_decision_id) || int8send(o.intent_source_revision) \
                || uuid_send(o.operation_id) || uuid_send(o.account_id) || uuid_send(r.world_id) \
                || int8send(o.issued_at_source) || int8send(o.expires_at_source) \
                || int2send(octet_length(r.profile_revision)::int2) || convert_to(r.profile_revision,'UTF8') \
                || int2send(octet_length(r.ruleset_revision)::int2) || convert_to(r.ruleset_revision,'UTF8') \
                || int2send(octet_length(r.content_revision)::int2) || convert_to(r.content_revision,'UTF8') \
                || int2send(octet_length(r.starter_template_revision)::int2) || convert_to(r.starter_template_revision,'UTF8') \
                || int2send(octet_length(r.name)::int2) || convert_to(r.name,'UTF8') \
                FROM game_character_roots r WHERE o.character_id=r.character_id AND r.character_id=encode($1,'hex')::uuid")
                .bind(id(41).as_slice()).execute(&mut *tx).await?;
            sqlx::query("UPDATE game_character_bootstrap_intent_floors f SET intent_binding=o.command_binding FROM game_character_operation_receipts o WHERE f.issuer_decision_id=o.issuer_decision_id")
                .execute(&mut *tx).await?;
            tx.commit().await?;
        }
        prepare_current_session(&h)
            .await
            .map_err(|e| format!("node-boot admission setup: {e}"))?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let mut deps = Dependencies::new()?;
        let (controller, pin) = if node_boot {
            let manifest = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../../content/spells.manifest.json");
            let mut input =
                crate::content::native_gameplay::NativeGameplayInput::from_manifest(&manifest)
                    .map_err(debug)?;
            // This test uses its tiny training map; gameplay and training bytes stay shipped.
            input.source_world = None;
            crate::content::native_gameplay::test_support::try_activate_input(
                deps.admitted.world_id,
                &input,
            )
            .map_err(debug)?
        } else {
            super::super::death_ml_loss_composed_fixtures::production_generation_with_pin(
                deps.admitted.world_id,
                "content-1",
            )?
        };
        let active = controller.active().ok_or("active")?;
        let native = active.native_gameplay().ok_or("native")?;
        let index = native.item_index().ok_or("item index")?;
        let world = super::world::training_world(
            index,
            deps.admitted,
            [1, 1],
            u32::from(second_start),
            STATUE_KEY,
        )?;
        let cells = world
            .movement_cells(deps.room.movement_cells())
            .map_err(debug)?;
        let cells = if second_start {
            use crate::content::{LogicalCell, ProjectV2DefinitionRef, ProjectV2Family};
            cells.with_bundle_house_for_test(
                ProjectV2DefinitionRef {
                    family: ProjectV2Family::House,
                    key: "oteryn:content.house.training-room".into(),
                    revision: "definition-r1".into(),
                },
                [
                    LogicalCell { x: 1, y: 0, z: 7 },
                    LogicalCell { x: 2, y: 0, z: 7 },
                ]
                .into(),
                LogicalCell { x: 0, y: 0, z: 7 },
            )
        } else {
            cells
        };
        let content_pin = ChannelContentPin::from_activation(
            deps.admitted.world_id,
            1,
            active.identity().server_artifact_digest(),
            active.identity().client_artifact_digest(),
            pin.frame_binding().digest(),
            world.map_revision_digest(),
            (1, 0, 7),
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
            content_pin,
        )
        .map_err(debug)?;
        let reservation = runtime
            .reserve_fresh_session(deps.admitted.game_session_id)
            .map_err(debug)?;
        deps.actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
        runtime
            .initialize_pinned_test_position(
                deps.actor,
                MovementLocalPosition {
                    x: 1,
                    y: 0,
                    floor: 7,
                },
            )
            .map_err(debug)?;
        deps.runtime = tokio::sync::Mutex::new(runtime);
        let mut owner = deps.owner(&h, &authority);
        owner.active_generation = Some(active);
        owner.movement_cells = (&cells).into();
        deps.initialize(&owner).await;
        let mut rates = TrainingRates::from_json(include_bytes!(
            "../../../../../../../rulesets/training/crystal-201189f-v1.json"
        ))
        .map_err(debug)?;
        rates.enabled = true;
        std::sync::Arc::get_mut(&mut owner.states)
            .expect("W02: isolated fixture state")
            .training
            .config = Some(Arc::new(rates));
        let mut admitted = deps.admitted;
        admitted.runtime_actor = Some(deps.actor);
        admitted.first_entry = FirstEntryOutcome::Positioned;
        let current =
            crate::durability::fresh_admission::FreshAdmissionStore::from_root(h.root.clone())
                .current_session(admitted.game_session_id)
                .await?;
        let fence = crate::gameplay_transport::item_fence_of(current).ok_or("fence")?;
        admitted.item_fence = Some(fence);
        deps.bind_lease(fence).await?;
        admitted.continuity.selected_capabilities =
            SelectedCapabilities::select(owner.offered_capabilities(), &[4, 6, 18, 21, 54])
                .ok_or("selection")?;
        assert!(admitted.continuity.selected_capabilities.contains(54));
        // A pre-training build may already have non-default 0141 stamina. Establish
        // its ordinary build through the real writer before seeding that legacy value.
        let gameplay = crate::durability::character_progression::CurrentCharacterGameplayFence {
            character_id: fence.character_id,
            game_session_id: fence.game_session_id,
            connection_generation: fence.connection_generation,
            character_lease_generation: fence.character_lease_generation,
            runtime_scope: fence.runtime_scope,
            scope_ownership_generation: fence.scope_ownership_generation,
            expected_character_revision: h
                .root
                .read_current_character(&authority, fence.character_id)
                .await
                .map_err(debug)?
                .revision,
        };
        // Node provisioning initializes a fresh Character from the served progression's
        // policy_for(root interpretation), then prepares its vocation under that context.
        if node_boot {
            let policy = active
                .progression()
                .ok_or("progression")?
                .policy_for(revisions[0], revisions[1], revisions[2])
                .map_err(debug)?;
            h.root
                .initialize_character_progression(
                    &authority,
                    &h.node,
                    gameplay,
                    crate::durability::character_progression::ProgressionInitializationRequest {
                        context: policy.context.clone(),
                        policy_revision: policy.policy_revision.clone(),
                        reward_revision: policy.reward_revision.clone(),
                        policy,
                    },
                )
                .await
                .map_err(|e| format!("node-boot progression initialization: {e:?}"))?;
        }
        let formula = crate::content::training_formula::CompiledTrainingFormula::from_profile(
            include_bytes!(
                "../../../../../../../tools/content-schema/native-gameplay/build-training.json"
            ),
            revisions[2],
        )
        .map_err(debug)?;
        let before = h
            .root
            .read_character_build_state(&authority, fence.character_id)
            .await
            .map_err(debug)?;
        let after =
            crate::durability::character_build::convert_vocation(&formula, &before, if legacy_mana { "monk" } else { "knight" })
                .map_err(debug)?;
        let mut slot = owner.revision_sequencer.acquire(fence.character_id).await;
        slot.commit_build(
            &h.root,
            &authority,
            &h.node,
            gameplay,
            crate::durability::character_build::BuildChangeRequest {
                occurrence: crate::durability::character_build::BuildOccurrence::from_bytes(id(78))
                    .map_err(debug)?,
                cause: crate::durability::character_build::BuildCause::VocationChoice,
                before,
                after,
                pruned_stance: None,
            },
            &formula,
            None,
        )
        .await
        .map_err(|e| format!("node-boot vocation preparation: {e:?}"))?;
        let next_sword_level = if level_boundary {
            use crate::durability::character_build::{
                BuildCause, BuildChangeRequest, BuildOccurrence, DurableBuildState,
            };
            let before = h
                .root
                .read_character_build_state(&authority, fence.character_id)
                .await
                .map_err(debug)?;
            let mut skills = before.skills();
            let sword_level = skills[2].0;
            let next_level = sword_level + 1;
            let required = formula
                .required(before.vocation(), 3, next_level)
                .ok_or("next sword level")?;
            let tries = required
                .checked_sub(10)
                .ok_or("sword level requires at least ten tries")?;
            skills[2] = (sword_level, tries);
            let after = DurableBuildState::new(before.vocation(), before.magic(), skills)
                .map_err(debug)?;
            slot.commit_build(
                &h.root,
                &authority,
                &h.node,
                gameplay,
                BuildChangeRequest {
                    occurrence: BuildOccurrence::from_bytes(id(79)).map_err(debug)?,
                    cause: BuildCause::Training,
                    before,
                    after,
                    pruned_stance: None,
                },
                &formula,
                None,
            )
            .await
            .map_err(|e| format!("sword level boundary preparation: {e:?}"))?;
            Some(next_level)
        } else {
            None
        };
        drop(slot);
        if legacy_mana {
            let gameplay = owner.current_quest_fence(admitted.game_session_id).await
                .map_err(|()| "legacy exercise fence")?.ok_or("legacy exercise fence")?;
            super::super::legacy_mana_fixture::training(
                (&h.root, &authority, &h.node), &h.pool, gameplay,
                crate::durability::character_build::BuildOccurrence::from_bytes(id(79))?,
                &formula, (2, 1825),
            ).await?;
        }
        sqlx::query("UPDATE game_character_build_state SET stamina_minutes=2339 WHERE character_id=encode($1,'hex')::uuid")
            .bind(fence.character_id.as_bytes().as_slice()).execute(&h.pool).await?;
        owner.admit_loop_training(&mut admitted).await;
        assert_eq!(admitted.first_entry, FirstEntryOutcome::Positioned);
        let stamina: i32 =
            sqlx::query_scalar("SELECT stamina_minutes FROM game_character_build_state")
                .fetch_one(&h.pool)
                .await?;
        assert_eq!(
            stamina, 2339,
            "first training marker preserves legacy stamina"
        );
        if terminal_readback {
            // Give this negative readback case a real native training build, so
            // an illicit rebase would observably change the live state.
            let build = h
                .root
                .read_character_build_state(&authority, fence.character_id)
                .await
                .map_err(debug)?;
            let runtime = owner.runtime.lock().await;
            let mut states = owner.states.spell_states.lock().await;
            let state = states
                .get_mut(&runtime, deps.actor, admitted.game_session_id)
                .ok_or("live trainer")?;
            *state = crate::spell::cast::PlayerSpellState::new(
                crate::spell::cast::CharacterCastFacts {
                    vocation: crate::spell::Vocation::from_key(build.vocation())
                        .ok_or("training vocation")?,
                    magic_level: u32::from(build.magic().0),
                    ..crate::gameplay_transport::actor_spell::tests::FACTS
                },
                0,
                0,
            )
            .ok_or("native trainer state")?;
            state.make_playable(owner.owner_now()).map_err(debug)?;
            state.load_owned_build(&build).map_err(debug)?;
            state
                .enable_owned_training(&build, native.training_formula().ok_or("formula")?)
                .map_err(debug)?;
        }
        // Existing fixture builders provision custody; production dispatch owns every tested write.
        let mut tx = h.pool.begin().await?;
        sqlx::query("SET LOCAL session_replication_role=replica")
            .execute(&mut *tx)
            .await?;
        sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
            "{}{}",
            crate::durability::item_fee_burn::test_support::item(
                70,
                "oteryn:item.tibia.i2854",
                "definition-r1",
                1
            ),
            crate::durability::item_fee_burn::test_support::item(
                72,
                if legacy_mana { "oteryn:item.tibia.i28556" } else { "oteryn:item.tibia.i28552" },
                "definition-r1",
                1
            )
        )))
        .execute(&mut *tx)
        .await?;
        sqlx::query("INSERT INTO game_item_container_slots(character_id,item_instance_id,world_id,placed_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,encode($4,'hex')::uuid)").bind(id(41).as_slice()).bind(id(70).as_slice()).bind(id(42).as_slice()).bind(id(74).as_slice()).execute(&mut *tx).await?;
        sqlx::query("INSERT INTO game_item_container_entries(character_id,parent_item_instance_id,item_instance_id,world_id,placement_ordinal,placed_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,encode($4,'hex')::uuid,1,encode($5,'hex')::uuid)").bind(id(41).as_slice()).bind(id(70).as_slice()).bind(id(72).as_slice()).bind(id(42).as_slice()).bind(id(75).as_slice()).execute(&mut *tx).await?;
        sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1)").bind(id(41).as_slice()).execute(&mut *tx).await?;
        tx.commit().await?;
        let dummy = ItemKey::MapBase {
            bundle_digest: world.base().digest(),
            placement_key: crate::map::view::placement_key(
                crate::map::overlay::TilePos {
                    x: 2,
                    y: 0,
                    floor: -7,
                },
                2,
            )
            .ok_or("placement")?,
            reset_epoch: 0,
        };
        let weapon = ItemKey::Instance(id(72));
        let mut items = SessionItemView::resume(ItemViewContinuity::default()).with_map_view();
        let (wh, dh) = if matches!(case, ExerciseCase::AtomicStop | ExerciseCase::Projection) {
        items
            .snapshot(
                owner
                    .observe_character_inventory(deps.actor, admitted.game_session_id)
                    .await
                    .ok_or("training inventory")?,
                None,
            )
            .map_err(debug)?;
        use crate::gameplay_transport::world_map::{MapUpdate, SessionMapView};
        use oteryn_protocol_oteryn::world_map::{MapOrigin, decode_world_map_snapshot};
        let Some(MapUpdate::Snapshot(snapshot)) = owner
            .observe_world_map(deps.actor, &mut SessionMapView::default().with_training_targets(true), &mut items)
            .await
            .ok_or("training map")?
            .map_err(debug)?
        else {
            return Err("training map snapshot".into());
        };
        let snapshot = decode_world_map_snapshot(&snapshot.payload).map_err(debug)?;
        let dh = snapshot
            .tiles
            .iter()
            .flat_map(|tile| &tile.items)
            .find_map(|item| match item.origin {
                MapOrigin::Handle(handle) if items.resolve(handle) == Some(dummy) => Some(handle),
                _ => None,
            })
            .ok_or("authored dummy MapBase handle")?;
        if matches!(case, ExerciseCase::Projection) {
            // The authored dummy projects on the actor's runtime wire floor with
            // its training handle before START can name it.
            assert_eq!(snapshot.header.origin.floor, 7, "exercise actor's wire floor");
            let definition = index
                .definition_ref("Item", "oteryn:item.tibia.i28558", "definition-r1")
                .ok_or("exercise dummy definition")?;
            assert!(
                snapshot.tiles.iter().flat_map(|tile| &tile.items).any(|item| {
                    item.origin == MapOrigin::Handle(dh)
                        && item.definition
                            == oteryn_protocol_oteryn::world_map::MapDefinition::Item(definition)
                }),
                "authored exercise dummy must carry its training handle",
            );
            eprintln!("POSTGRES_CASE_COMPLETED exercise_dummy_projects_at_the_runtime_floor_before_start");
            return Ok(());
        }
        (items.table().handle(&weapon).ok_or("exercise weapon handle")?, dh)
        } else {
        items
            .map_view(&[weapon, dummy], |table| {
                Ok((
                    table.handle(&weapon).ok_or(
                        crate::gameplay_transport::item_view::ItemViewError::LimitExceeded,
                    )?,
                    table.handle(&dummy).ok_or(
                        crate::gameplay_transport::item_view::ItemViewError::LimitExceeded,
                    )?,
                ))
            })
            .map_err(debug)?
        };
        let mut start = vec![8, 1];
        field(&mut start, 16, wh.get());
        field(&mut start, 24, dh.get());
        let command = UseCommand {
            game_session_id: admitted.game_session_id,
            command_id: 1,
            item_fence: Some(fence),
        };
        if matches!(case, ExerciseCase::AtomicStop) {
            assert_dummy_refuses_move(&owner, deps.actor, command, dh, &mut items).await?;
            assert_eq!(items.resolve(dh), Some(dummy));
            let mut bad_target = vec![8, 1];
            field(&mut bad_target, 16, wh.get());
            field(&mut bad_target, 24, wh.get());
            assert_eq!(
                crate::gameplay_transport::loop_training::wire::dispatch(
                    &owner,
                    admitted,
                    command,
                    COMMAND_TYPE_EXERCISE_TRAINING,
                    &bad_target,
                    Some(&items),
                )
                .await,
                Some(TrainingResult::REFUSED)
            );
            assert_eq!(owner.idle_training(admitted).await, Some(false));
        }
        let mut without = admitted;
        without.continuity.selected_capabilities = SelectedCapabilities::NONE;
        assert_eq!(
            boxed_training_command(&owner, without, command, 67, &start, Some(&items))
                .await
                .ok_or("capability refusal")?
                .disposition,
            4
        );
        let mut stale = admitted;
        let mut stale_fence = fence;
        stale_fence.connection_generation =
            crate::foundation::ConnectionGeneration::new(2).map_err(debug)?;
        stale.item_fence = Some(stale_fence);
        assert_eq!(
            boxed_training_command(
                &owner,
                stale,
                UseCommand {
                    item_fence: Some(stale_fence),
                    ..command
                },
                67,
                &start,
                Some(&items)
            )
            .await
            .ok_or("stale refusal")?
            .disposition,
            4
        );
        // Freeze the fixture clock before the Run chooses its first tick.
        // No clock guard may hold an Arc during the config take/restore below.
        owner.states.test_owner_time.store(
            owner.owner_now().get().saturating_add(1),
            std::sync::atomic::Ordering::Relaxed,
        );
        let exercise_event = matches!(case, ExerciseCase::AtomicStop);
        let boundary = match case {
            _ if split_boundary => Some(1_788_508_800), // September opening
            ExerciseCase::AtomicStop
            | ExerciseCase::PeriodicBoundary
            | ExerciseCase::CancelledReadback => Some(1_788_508_800),
            ExerciseCase::TerminalReadback => Some(1_795_424_400), // November closing
            _ => None,
        };
        let schedule = oteryn_gameplay_foundation::scheduled_events::content_schedule();
        let periodic_boundary = matches!(
            case,
            ExerciseCase::PeriodicBoundary | ExerciseCase::CancelledReadback
        );
        let lead = if level_boundary {
            0
        } else if split_boundary || periodic_boundary {
            3
        } else {
            1
        };
        let exercise_clock = boundary.map(|edge| test_clock::set(schedule.clone(), edge - lead));
        let begin = boxed_training_command(&owner, admitted, command, 67, &start, Some(&items));
        let result = if second_start {
            crate::gameplay_transport::connection::with_connection_trace(
                EXERCISE_TIMING_TRACE,
                begin,
            )
            .await
        } else {
            begin.await
        }
        .ok_or("known start")?;
        assert_eq!(result.disposition, 1, "{result:?}");
        assert_eq!(result.charges, 500);
        if legacy_mana {
            owner.states.test_owner_time.fetch_add(2_000_000, std::sync::atomic::Ordering::Relaxed);
            let stopped = crate::gameplay_transport::loop_training::wire::dispatch(
                &owner, admitted, UseCommand { command_id: 2, ..command },
                COMMAND_TYPE_EXERCISE_TRAINING, &[8, 3], Some(&items),
            ).await.ok_or("exercise stop")?;
            assert_eq!((stopped.disposition, stopped.charges), (2, 499));
            let paid: i64 = sqlx::query_scalar("SELECT gain FROM game_character_exercise_receipts")
                .fetch_one(&h.pool).await?;
            assert_eq!(paid, 600);
            let build = h.root.read_character_build_state(&authority, fence.character_id).await?;
            assert_eq!(build.magic(), (3, 4));
            eprintln!("LEGACY_MANA_EXERCISE_POSTGRES_CASE_EXECUTED magic={:?}", build.magic());
            drop(owner);
            drop(authority);
            drop(seal);
            return h.cleanup().await;
        }
        drop(exercise_clock);
        if periodic_boundary {
            let edge = boundary.ok_or("opening boundary")?;
            periodic_boundary_readback(
                &h,
                &owner,
                deps.actor,
                admitted,
                schedule,
                edge,
                matches!(case, ExerciseCase::CancelledReadback),
            )
            .await?;
            drop(owner);
            drop(authority);
            drop(seal);
            return h.cleanup().await;
        }
        if split_boundary {
            let edge = boundary.ok_or("opening boundary")?;
            let _clock = test_clock::set(schedule.clone(), edge + if level_boundary { 4 } else { 1 });
            owner.states.test_owner_time.fetch_add(4_000_000, std::sync::atomic::Ordering::Relaxed);
            if matches!(case, ExerciseCase::SplitBoundary) {
                use crate::gameplay_transport::loop_training::EXERCISE_READBACK_BARRIER;
                use std::future::{Future, poll_fn};
                use std::task::Poll;

                assert_eq!(owner.idle_training(admitted).await, Some(true));
                let observer = {
                    let mut runtime = owner.runtime.lock().await;
                    let session = crate::foundation::GameSessionId::decode(&id(110)).map_err(debug)?;
                    let reservation = runtime.reserve_fresh_session(session).map_err(debug)?;
                    let actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
                    let position = runtime.read_actor_position(deps.actor).map_err(debug)?.position();
                    runtime.initialize_pinned_test_position(actor, position).map_err(debug)?;
                    actor
                };
                let barrier = Arc::new((tokio::sync::Notify::new(), tokio::sync::Notify::new()));
                let stop = crate::gameplay_transport::loop_training::wire::dispatch(
                    &owner,
                    admitted,
                    UseCommand { command_id: 2, ..command },
                    COMMAND_TYPE_EXERCISE_TRAINING,
                    &[8, 3],
                    Some(&items),
                );
                let inspect = async {
                    // Let the first checkpoint finish. Stall only the second receipt's
                    // session read, after the checkpoint transaction has committed.
                    barrier.0.notified().await;
                    barrier.1.notify_one();
                    barrier.0.notified().await;
                    let mut blocker = h.pool.begin().await?;
                    let pid: i32 = sqlx::query_scalar("SELECT pg_backend_pid()")
                        .fetch_one(&mut *blocker).await?;
                    sqlx::query("LOCK TABLE game_durability_reconnect_sessions IN ACCESS EXCLUSIVE MODE")
                        .execute(&mut *blocker).await?;
                    barrier.1.notify_one();
                    loop {
                        let blocked: bool = sqlx::query_scalar(
                            "SELECT EXISTS (SELECT 1 FROM pg_stat_activity
                             WHERE datname=current_database() AND $1=ANY(pg_blocking_pids(pid))
                             AND query LIKE 'LOCK TABLE %')",
                        )
                        .bind(pid)
                        .fetch_one(&h.pool)
                        .await?;
                        if blocked {
                            break;
                        }
                        tokio::time::sleep(Duration::from_millis(5)).await;
                    }
                    let mut observe = std::pin::pin!(owner.observe_actor_position(observer));
                    let position = poll_fn(|cx| Poll::Ready(observe.as_mut().poll(cx))).await;
                    blocker.rollback().await?;
                    Ok::<_, sqlx::Error>(position)
                };
                let (stopped, position) = tokio::time::timeout(Duration::from_secs(15), async {
                    tokio::join!(EXERCISE_READBACK_BARRIER.scope(Arc::clone(&barrier), stop), inspect)
                }).await?;
                assert!(matches!(position?, Poll::Ready(Some(_))), "position read must complete while checkpoint readback waits on SQL");
                let stopped = stopped.ok_or("boundary stop")?;
                assert_eq!((stopped.disposition, stopped.charges), (2, 498));
            } else {
                let stop = async |command_id| {
                    crate::gameplay_transport::loop_training::wire::dispatch(
                        &owner,
                        admitted,
                        UseCommand { command_id, ..command },
                        COMMAND_TYPE_EXERCISE_TRAINING,
                        &[8, 3],
                        Some(&items),
                    ).await
                };
                match case {
                    ExerciseCase::BusySplitRelease => {
                        use crate::gameplay_transport::{GraceExpiryResult, TerminalRelease};
                        let controller = admitted.controller.ok_or("controller")?;
                        let release = owner.release_terminal(admitted, TerminalRelease::StaffKick(controller.transport));
                        assert_eq!(with_busy_commit(owner.root, 2, true, release).await?, GraceExpiryResult::Released);
                    }
                    ExerciseCase::BusySplitStop | ExerciseCase::BusyLevelStop => {
                        use oteryn_protocol_oteryn::CommandStatus;
                        assert_eq!(
                            with_busy_commit(
                                owner.root, 2, false,
                                exercise_command_reply(&owner, admitted, COMMAND_TYPE_EXERCISE_TRAINING, &[8, 3]),
                            ).await??,
                            (CommandStatus::Rejected, encode_training_result(TrainingResult::REFUSED).map_err(debug)?),
                            "wire Stop must reply while the holder is still busy"
                        );
                    }
                    ExerciseCase::BusySplitTurn => {
                        use oteryn_protocol_oteryn::{
                            CommandStatus, target_move,
                            world_spatial::{CAPABILITY_PACED_MOVEMENT_V1, StepDirection},
                        };
                        let mut wire = admitted;
                        wire.continuity.selected_capabilities = SelectedCapabilities::select(
                            owner.offered_capabilities(),
                            &[4, 6, CAPABILITY_PACED_MOVEMENT_V1, 18, 21, 54, target_move::CAPABILITY_TARGET_MOVE_V1],
                        ).ok_or("turn capability selection")?;
                        assert!(wire.continuity.selected_capabilities.command_selected(target_move::COMMAND_TYPE_TARGET_MOVE_INTENT));
                        let turn = target_move::encode_target_move_intent(
                            target_move::TargetMoveIntent::Turn(StepDirection::West),
                        ).map_err(debug)?;
                        let (status, _) = with_busy_commit(
                            owner.root, 1, false,
                            exercise_command_reply(&owner, wire, target_move::COMMAND_TYPE_TARGET_MOVE_INTENT, &turn),
                        ).await??;
                        assert_eq!(status, CommandStatus::Rejected, "Turn must wait for exercise to stop");
                    }
                    _ => {}
                }
                if !matches!(case, ExerciseCase::BusySplitRelease) {
                    assert_eq!(owner.idle_training(admitted).await, Some(true));
                    let stopped = stop(3).await.ok_or("boundary stop")?;
                    assert_eq!((stopped.disposition, stopped.charges), (2, 498));
                }
            }
            assert_eq!(owner.idle_training(admitted).await, Some(false));
            let receipts: Vec<(i32, i64)> = sqlx::query_as(
                "SELECT charges_before - charges_after, gain FROM game_character_exercise_receipts ORDER BY committed_character_revision"
            ).fetch_all(&h.pool).await?;
            if let Some(level) = next_sword_level {
                assert_eq!(receipts, [(1, 14), (1, 14)]);
                let build = h.root.read_character_build_state(&authority, fence.character_id).await?;
                assert_eq!(build.skills()[2], (level, 18));
            } else {
                assert_eq!(receipts, [(1, 7), (1, 14)]);
            }
            drop(owner);
            drop(authority);
            drop(seal);
            return h.cleanup().await;
        }
        if matches!(case, ExerciseCase::Shutdown) {
            use crate::gameplay_transport::last_position::AdmissionPosition;
            owner.states.test_owner_time.fetch_add(2_000_000, std::sync::atomic::Ordering::Relaxed);
            assert!(owner.training_before_save(deps.actor, admitted.game_session_id, false).await);
            let receipts = || sqlx::query_scalar::<_, i64>("SELECT count(*) FROM game_character_exercise_receipts")
                .fetch_one(&h.pool);
            assert_eq!(receipts().await?, 0, "the tick is still only in memory");
            {
                let runtime = owner.runtime.lock().await;
                assert!(!owner.states.spell_states.lock().await.has_training_to_flush(
                    &runtime, deps.actor, admitted.game_session_id,
                ));
            }
            assert!(owner.track_restored(
                admitted.game_session_id, deps.actor, &AdmissionPosition::FirstLogin, gameplay,
            ));
            let mut settled = std::collections::HashSet::new();
            assert_eq!(owner.flush_spell_training(&mut settled).await, 0);
            assert!(settled.contains(&admitted.game_session_id));
            assert_eq!(receipts().await?, 1, "shutdown must checkpoint the exercise-only tick");
            assert_eq!(owner.idle_training(admitted).await, Some(false));
            drop(owner);
            drop(authority);
            drop(seal);
            return h.cleanup().await;
        }
        if second_start {
            let ItemKey::MapBase {
                bundle_digest,
                placement_key,
                ..
            } = dummy
            else {
                return Err("house dummy placement key".into());
            };
            let placement = placement_key.to_string();
            let lease = || {
                sqlx::query_as::<_, (String, i64)>(
                    "SELECT game_session_id::text, lease_until_ms \
                     FROM game_exercise_dummy_reservations \
                     WHERE world_id = encode($1, 'hex')::uuid \
                       AND base_bundle_digest = $2 AND placement_key = $3::text::numeric",
                )
                .bind(admitted.world_id.as_bytes().as_slice())
                .bind(bundle_digest.as_slice())
                .bind(&placement)
                .fetch_optional(&h.pool)
            };
            let original = lease()
                .await?
                .ok_or("first Start must reserve the house dummy")?;
            assert_eq!(
                original.0,
                crate::gameplay_transport::canonical_uuid(admitted.game_session_id.as_bytes())
            );
            let send = async |id, payload: &[u8]| {
                crate::gameplay_transport::connection::with_connection_trace(
                    EXERCISE_TIMING_TRACE,
                    boxed_training_command(
                        &owner,
                        admitted,
                        UseCommand {
                            command_id: id,
                            ..command
                        },
                        COMMAND_TYPE_EXERCISE_TRAINING,
                        payload,
                        Some(&items),
                    ),
                )
                .await
            };
            // The initial Start exhaust has elapsed, with five charges due on the first run.
            let clock = &owner.states.test_owner_time;
            clock.fetch_add(10_000_000, std::sync::atomic::Ordering::Relaxed);
            assert_eq!(
                owner.training_activity(admitted, COMMAND_TYPE_EXERCISE_TRAINING).await,
                Some(true)
            );
            assert_eq!(send(2, &start).await, Some(TrainingResult::REFUSED));
            assert_eq!(
                lease().await?.as_ref(),
                Some(&original),
                "repeat Start must leave the first lease intact"
            );
            let status = send(3, &[8, 2]).await.ok_or("running Status")?;
            assert_eq!((status.disposition, status.charges), (1, 495));

            // An overdue checkpoint must still wait for cadence or an explicit Status/Stop.
            clock.fetch_add(50_000_000, std::sync::atomic::Ordering::Relaxed);
            assert_eq!(
                owner.training_activity(admitted, COMMAND_TYPE_EXERCISE_TRAINING).await,
                Some(true)
            );
            assert_eq!(send(4, &start).await, Some(TrainingResult::REFUSED));
            assert_eq!(
                lease().await?,
                Some(original),
                "a due checkpoint must leave the lease intact on repeat Start"
            );
            let checkpoints: i64 =
                sqlx::query_scalar("SELECT count(*) FROM game_character_exercise_receipts")
                    .fetch_one(&h.pool)
                    .await?;
            assert_eq!(
                checkpoints, 0,
                "repeat Start must leave the first checkpoint due"
            );
            let stopped = send(5, &[8, 3]).await.ok_or("explicit Stop")?;
            assert_eq!(stopped.disposition, 2);
            assert!(
                stopped.charges < status.charges,
                "Stop settles charges due on the first run"
            );
            assert!(
                lease().await?.is_none(),
                "explicit Stop releases the house dummy"
            );
            drop(owner);
            drop(authority);
            drop(seal);
            return h.cleanup().await;
        }
        assert_eq!(
            owner.gameplay_idle_exemptions(admitted).await,
            Some((true, false)),
            "IDLEKICK reads the real exercise owner"
        );
        assert_eq!(
            owner.gameplay_idle_exemptions(stale).await,
            None,
            "IDLEKICK does not accept a stale trainer fence"
        );
        // An unavailable checkpoint must retain the run before the session is detached.
        let rates = std::sync::Arc::get_mut(&mut owner.states)
            .expect("W02: isolated fixture state")
            .training
            .config
            .take();
        assert!(
            !owner
                .reconcile_spells_before_control_loss(deps.actor, admitted.game_session_id)
                .await,
            "unknown training save must block control loss"
        );
        std::sync::Arc::get_mut(&mut owner.states)
            .expect("W02: isolated fixture state")
            .training
            .config = rates;
        assert_eq!(
            owner.training_activity(stale, 1).await,
            None,
            "stale connection cannot stop the current trainer"
        );
        assert_eq!(
            boxed_training_command(&owner, admitted, command, 67, &[8, 2], Some(&items))
                .await
                .ok_or("current trainer")?
                .disposition,
            1
        );

        // Busy/readback inspection must not accrue extra real-time ticks.
        let _clock = owner.freeze_owner_clock_for_test();
        owner
            .states
            .test_owner_time
            .fetch_add(2_000_000, std::sync::atomic::Ordering::Relaxed);
        let tick_clock = boundary.map(|edge| test_clock::set(schedule.clone(), edge + 1));
        assert!(
            owner
                .training_before_save(deps.actor, admitted.game_session_id, false)
                .await,
            "accrue one tick without checkpointing"
        );
        drop(tick_clock);
        // A later checkpoint or replay must retain the rate already earned.
        let _checkpoint_clock = boundary.map(|edge| test_clock::set(schedule.clone(), edge - 1));
        let held =
            crate::gameplay_transport::fixture_checkout(owner.root.checkout_semantic_pass())?;
        assert!(
            !owner
                .training_before_save(deps.actor, admitted.game_session_id, true)
                .await,
            "a busy fence is uncertain, not a completed training stop"
        );
        assert_eq!(owner.idle_training(admitted).await, Some(true));
        held.run(|_, _| Box::pin(async { Ok(()) })).await?;
        let before_checkpoint: i64 =
            sqlx::query_scalar("SELECT count(*) FROM game_character_exercise_receipts")
                .fetch_one(&h.pool)
                .await?;
        assert_eq!(before_checkpoint, 0);

        // Pause a real checkpoint before its live readback, then make only that
        // read unavailable. Both the run and its known receipt must survive.
        use crate::gameplay_transport::loop_training::EXERCISE_READBACK_BARRIER;
        let barrier = Arc::new((tokio::sync::Notify::new(), tokio::sync::Notify::new()));
        let mut stopping = Box::pin(EXERCISE_READBACK_BARRIER.scope(
            Arc::clone(&barrier),
            owner.training_before_save(deps.actor, admitted.game_session_id, true),
        ));
        tokio::select! {
            () = barrier.0.notified() => {}
            result = stopping.as_mut() =>
                return Err(format!("exercise ended before its committed readback: {result}").into()),
        }
        let held =
            crate::gameplay_transport::fixture_checkout(owner.root.checkout_semantic_pass())?;
        barrier.1.notify_one();
        assert!(
            !stopping.await,
            "busy readback must retain the known receipt"
        );
        assert_eq!(owner.idle_training(admitted).await, Some(true));
        held.run(|_, _| Box::pin(async { Ok(()) })).await?;
        let committed: (i64, i64) = sqlx::query_as(
            "SELECT (SELECT count(*) FROM game_character_exercise_receipts), \
             (SELECT sword_tries FROM game_character_build_state)",
        )
        .fetch_one(&h.pool)
        .await?;
        let expected_gain = if exercise_event { 14 } else { 7 };
        assert_eq!(committed, (1, expected_gain));

        if terminal_readback {
            let before_live = {
                let runtime = owner.runtime.lock().await;
                let states = owner.states.spell_states.lock().await;
                states
                    .get(&runtime, deps.actor, admitted.game_session_id)
                    .ok_or("live trainer before terminal release")?
                    .clone()
            };
            let controller = admitted.controller.ok_or("controller")?;
            let store =
                crate::durability::fresh_admission::FreshAdmissionStore::from_root(h.root.clone());
            let released = store
                .release_logout_session(
                    admitted.game_session_id,
                    &crate::gameplay_transport::canonical_uuid(&controller.account_id),
                    controller.transport,
                )
                .await?;
            assert!(matches!(
                released,
                crate::durability::fresh_admission::ExpiredLossReleaseV1::Released { .. }
            ));
            let terminal = store.current_session(admitted.game_session_id).await?;
            assert_eq!(
                terminal.session_state(),
                crate::foundation::GameSessionState::Terminal
            );
            assert_eq!(
                crate::gameplay_transport::item_fence_of(terminal),
                Some(fence),
                "terminal release alone does not change the item-fence fields"
            );
            assert!(
                owner
                    .training_before_save(deps.actor, admitted.game_session_id, true)
                    .await,
                "confirmed terminal authority ends the old trainer"
            );
            assert_eq!(owner.idle_training(admitted).await, Some(false));
            {
                let runtime = owner.runtime.lock().await;
                let states = owner.states.spell_states.lock().await;
                assert_eq!(
                    states.get(&runtime, deps.actor, admitted.game_session_id),
                    Some(&before_live),
                    "a historical receipt cannot rebase a terminal actor"
                );
            }
            let receipt_count: i64 =
                sqlx::query_scalar("SELECT count(*) FROM game_character_exercise_receipts")
                    .fetch_one(&h.pool)
                    .await?;
            assert_eq!(receipt_count, 1);
            drop(store);
            drop(_clock);
            owner
                .states
                .test_owner_time
                .store(0, std::sync::atomic::Ordering::Relaxed);
            drop(owner);
            drop(authority);
            drop(seal);
            return h.cleanup().await;
        }

        // A second checkpoint call would hit the barrier again and fail this
        // check, even an idempotent replay that leaves the receipt count at one.
        let finishing = EXERCISE_READBACK_BARRIER.scope(
            Arc::clone(&barrier),
            boxed_training_command(
                &owner,
                admitted,
                UseCommand {
                    command_id: 2,
                    ..command
                },
                67,
                &[8, 3],
                Some(&items),
            ),
        );
        let result = tokio::select! {
            () = barrier.0.notified() =>
                return Err("readback replayed an already committed exercise checkpoint".into()),
            result = finishing => result,
        }
        .ok_or("known stop")?;
        assert_eq!(result.disposition, 2);
        assert_eq!(result.charges, 499);
        assert_eq!(
            owner.gameplay_idle_exemptions(admitted).await,
            Some((false, false)),
            "IDLEKICK resumes after the real training stop"
        );
        let stored:(i32,i64,i64)=sqlx::query_as("SELECT (SELECT charges FROM game_item_timed_states WHERE item_instance_id=encode($1,'hex')::uuid),(SELECT sword_tries FROM game_character_build_state),(SELECT count(*) FROM game_character_exercise_receipts)").bind(id(72).as_slice()).fetch_one(&h.pool).await?;
        assert_eq!(stored, (499, expected_gain, 1));
        let occurrence:Vec<u8>=sqlx::query_scalar("SELECT uuid_send(build_occurrence_id) FROM game_character_exercise_receipts ORDER BY committed_character_revision LIMIT 1").fetch_one(&h.pool).await?;
        let request = crate::durability::exercise_training::ExerciseCheckpoint {
            occurrence: crate::durability::character_build::BuildOccurrence::from_bytes(
                occurrence.try_into().map_err(|_| "occurrence bytes")?,
            )
            .map_err(debug)?,
            event_id: id(208),
            weapon: id(72),
            definition: crate::durability::item_timed_state::TimedDefinitionFacts {
                definition: crate::durability::item_mint::TypedDefinitionRef {
                    family: "Item".into(),
                    production_key: "oteryn:item.tibia.i28552".into(),
                    revision_ref: "definition-r1".into(),
                },
                full: crate::domain::timed_item::TimedValues::new(Some(500), None)
                    .map_err(debug)?,
                lit_continuous: false,
            },
            before: crate::durability::exercise_training::TrainingWeapon {
                revision: 0,
                charges: 500,
            },
            spent: 1,
            family: 3,
            rate_at_unix_seconds: boundary.map_or(0, |edge| edge + 1),
            gain_per_charge: u64::try_from(expected_gain)?,
        };
        let context = crate::durability::loop_training::TrainingContext {
            rates: owner
                .states
                .training
                .config
                .as_ref()
                .ok_or("rates")?
                .clone(),
            formula: native.training_formula().ok_or("formula")?.clone(),
            progression: active.progression().cloned(),
        };
        let stale = crate::durability::character_progression::CurrentCharacterGameplayFence {
            connection_generation: crate::foundation::ConnectionGeneration::new(2)
                .map_err(debug)?,
            ..super::super::fixture::fence(1)?
        };
        let replay = h
            .root
            .commit_exercise_training(&authority, &h.node, stale, context.clone(), request.clone())
            .await
            .map_err(debug)?;
        assert_eq!(replay.weapon.charges, 499);
        assert_eq!(replay.revision.get(), result.revision);
        let mut conflict = request.clone();
        conflict.spent = 2;
        assert!(
            h.root
                .commit_exercise_training(&authority, &h.node, stale, context.clone(), conflict)
                .await
                .is_err()
        );
        let mut fenced = request;
        fenced.occurrence =
            crate::durability::character_build::BuildOccurrence::from_bytes(id(209))
                .map_err(debug)?;
        assert!(
            h.root
                .commit_exercise_training(&authority, &h.node, stale, context, fenced)
                .await
                .is_err()
        );
        let result_bytes = encode_training_result(result).map_err(debug)?;
        assert!(!result_bytes.is_empty());
        // A complete command envelope passes through the production connection as well.
        let bytes = oteryn_protocol_oteryn::encode_client_command(
            1,
            &oteryn_protocol_oteryn::ClientCommandValue {
                command_id: 1,
                command_type: 67,
                payload: &[8, 2],
            },
        )
        .map_err(debug)?;
        let mut framed = u32::try_from(bytes.len())?.to_be_bytes().to_vec();
        framed.extend(bytes);
        let (_, output) = super::super::weather_wire_fixtures::fixture_access::serve_input(
            &owner, admitted, &framed,
        )
        .await?;
        let mut reader = output.as_slice();
        let mut results = 0;
        while !reader.is_empty() {
            let frame = crate::gameplay_transport::tcp_tls::read_frame(&mut reader).await?;
            let envelope = oteryn_protocol_oteryn::decode_wire_envelope(&frame).map_err(debug)?;
            if envelope.message_type() == oteryn_protocol_oteryn::MessageType::CommandResult {
                let response = oteryn_protocol_oteryn::decode_command_result(envelope.payload())
                    .map_err(debug)?;
                assert_eq!(
                    response.status,
                    oteryn_protocol_oteryn::CommandStatus::Accepted
                );
                assert_eq!(response.payload, result_bytes);
                results += 1;
            }
        }
        assert_eq!(
            results, 1,
            "a real command result, not just a join snapshot"
        );
        let count: i64 =
            sqlx::query_scalar("SELECT count(*) FROM game_character_exercise_receipts")
                .fetch_one(&h.pool)
                .await?;
        assert_eq!(count, 1);

        // Restart the same public dummy after its cooldown, then drive the real owner cadence
        // through every remaining charge, including the atomic last-charge expiry BURN.
        owner
            .states
            .test_owner_time
            .fetch_add(7_000_000, std::sync::atomic::Ordering::Relaxed);
        let receipts_before: i64 =
            sqlx::query_scalar("SELECT count(*) FROM game_character_exercise_receipts")
                .fetch_one(&h.pool)
                .await?;
        let refused = boxed_training_command(
            &owner,
            admitted,
            UseCommand {
                command_id: 30,
                ..command
            },
            67,
            &start,
            Some(&items),
        )
        .await
        .ok_or("nine-second restart refusal")?;
        assert_eq!(refused.disposition, 4);
        let receipts_after: i64 =
            sqlx::query_scalar("SELECT count(*) FROM game_character_exercise_receipts")
                .fetch_one(&h.pool)
                .await?;
        assert_eq!(receipts_after, receipts_before);
        owner
            .states
            .test_owner_time
            .fetch_add(1_000_000, std::sync::atomic::Ordering::Relaxed);
        let result = boxed_training_command(
            &owner,
            admitted,
            UseCommand {
                command_id: 3,
                ..command
            },
            67,
            &start,
            Some(&items),
        )
        .await
        .ok_or("restart exercise")?;
        assert_eq!(result.disposition, 1);
        owner
            .states
            .test_owner_time
            .fetch_add(1_000_000_000, std::sync::atomic::Ordering::Relaxed);
        for _ in 0..32 {
            assert!(
                owner
                    .training_before_save(deps.actor, admitted.game_session_id, false)
                    .await
            );
        }
        let spent:(i16,Option<i32>)=sqlx::query_as("SELECT i.lifecycle,t.charges FROM game_item_instances i JOIN game_item_timed_states t USING(item_instance_id) WHERE i.item_instance_id=encode($1,'hex')::uuid").bind(id(72).as_slice()).fetch_one(&h.pool).await?;
        assert_eq!(spent.0, 2);
        assert!(
            spent.1.is_some_and(|charges| charges > 0),
            "TIMED0 expiry retains its last nonzero row"
        );
        let total:i64=sqlx::query_scalar("SELECT sum(charges_before-charges_after)::bigint FROM game_character_exercise_receipts").fetch_one(&h.pool).await?;
        assert_eq!(total, 500);

        // Statue activation is the same real dispatch boundary; an undelivered/free account
        // cannot set a skill or end its session.
        let statue = ItemKey::MapBase {
            bundle_digest: world.base().digest(),
            placement_key: crate::map::view::placement_key(
                crate::map::overlay::TilePos {
                    x: 2,
                    y: 0,
                    floor: -7,
                },
                1,
            )
            .ok_or("statue")?,
            reset_epoch: 0,
        };
        let sh = items
            .map_view(&[statue], |table| {
                table
                    .handle(&statue)
                    .ok_or(crate::gameplay_transport::item_view::ItemViewError::LimitExceeded)
            })
            .map_err(debug)?;
        let mut statue_bytes = Vec::new();
        field(&mut statue_bytes, 8, sh.get());
        let refused = boxed_training_command(
            &owner,
            admitted,
            UseCommand {
                command_id: 4,
                ..command
            },
            66,
            &statue_bytes,
            Some(&items),
        )
        .await
        .ok_or("statue refusal")?;
        assert_eq!(refused.disposition, 4);
        let (consumer, clock, activation, _) =
            crate::gameplay_transport::spell_premium_coordinator::purchase_fixture::current(id(40));
        let undelivered =
            crate::gameplay_transport::spell_premium_coordinator::SpellPremiumCoordinator::new(
                consumer.clone(),
                Some(clock.clone()),
                None,
                Some(h.root.clone()),
            );
        owner.premium_coordinator = Some(&undelivered);
        assert_eq!(
            boxed_training_command(
                &owner,
                admitted,
                UseCommand {
                    command_id: 5,
                    ..command
                },
                66,
                &statue_bytes,
                Some(&items)
            )
            .await
            .ok_or("NotActivated refusal")?
            .disposition,
            4
        );
        h.root
            .latch_premium_activation(
                &activation.activation_id,
                activation.switch_over_us,
                activation.switch_over_us + 60_000_000,
            )
            .await
            .map_err(debug)?;
        let premium =
            crate::gameplay_transport::spell_premium_coordinator::SpellPremiumCoordinator::new(
                consumer,
                Some(clock),
                Some(activation),
                Some(h.root.clone()),
            );
        owner.premium_coordinator = Some(&premium);
        let logged_out = boxed_training_command(
            &owner,
            admitted,
            UseCommand {
                command_id: 5,
                ..command
            },
            66,
            &statue_bytes,
            Some(&items),
        )
        .await
        .ok_or("statue logout")?;
        assert_eq!(logged_out.disposition, 3);
        assert_eq!(logged_out.pool_seconds, 43200);
        let before = h
            .root
            .read_character_build_state(&authority, fence.character_id)
            .await
            .map_err(debug)?;
        let state:(i16,i16)=sqlx::query_as("SELECT (SELECT session_state FROM game_durability_reconnect_sessions WHERE game_session_id=encode($1,'hex')::uuid),(SELECT offline_skill FROM game_character_build_state)").bind(id(50).as_slice()).fetch_one(&h.pool).await?;
        assert_eq!(state, (3, 3));
        // Move only the test's DB clock anchors back; production takes no elapsed-time input.
        let mut tx = h.pool.begin().await?;
        sqlx::query("SET LOCAL session_replication_role=replica")
            .execute(&mut *tx)
            .await?;
        sqlx::query("UPDATE game_durability_reconnect_sessions SET training_created_at_us=training_created_at_us-2000000000 WHERE game_session_id=encode($1,'hex')::uuid").bind(id(50).as_slice()).execute(&mut *tx).await?;
        // Twenty minutes offline leaves ten minutes of training after the initial delay.
        sqlx::query("UPDATE game_character_training_markers SET committed_at_us=committed_at_us-1200000000,as_of_us=as_of_us-1200000000 WHERE cause='logout'").execute(&mut *tx).await?;
        sqlx::query("UPDATE game_character_build_receipts b SET committed_at=m.committed_at_us/1000 FROM game_character_training_markers m WHERE b.build_occurrence_id=m.build_occurrence_id AND m.cause='logout'").execute(&mut *tx).await?;
        tx.commit().await?;
        let now: i64 =
            sqlx::query_scalar("SELECT floor(extract(epoch FROM clock_timestamp()))::bigint")
                .fetch_one(&h.pool)
                .await?;
        let mut source = super::super::fresh_fixture::fresh::Source::new(now)?;
        let keys = source
            .rows
            .iter()
            .map(|row| row.key.clone())
            .collect::<Vec<_>>();
        source.rows =
            crate::durability::admission_authority_guards::AdmissionGuardStore::from_root(
                h.root.clone(),
            )
            .load(&keys)
            .await?
            .into_iter()
            .collect::<Option<Vec<_>>>()
            .ok_or("current source publications")?;
        // Re-observe and publish the fixture Platform security/signing sources through their
        // existing owner API. A spent-weapon run outlives FND's five-second evidence window.
        let mut refresh = super::super::fresh_fixture::fresh::Source::new(now)?;
        refresh.rows=source.rows.iter().filter(|row|matches!(row.key,crate::foundation::admission_authority_publication::AdmissionAuthorityGuardKeyV1::Account {..}|crate::foundation::admission_authority_publication::AdmissionAuthorityGuardKeyV1::SigningTrust {..})).cloned().collect();
        for row in &mut refresh.rows {
            row.precondition=crate::foundation::admission_authority_publication::AdmissionPublicationPreconditionV1::CompareAndSet {expected_publication_revision:row.publication_revision};
            row.publication_revision += 1;
            row.source.source_revision += 1;
            row.source.decision_identity =
                format!("training-fresh-source-{}", row.source.source_revision);
            row.source.source_observed_at = now;
            if let crate::foundation::admission_authority_publication::AdmissionAuthorityGuardStateV1::Account {security,..}=&mut row.state {
                security.provenance.publication_revision=row.publication_revision;
                security.provenance.source_revision=row.source.source_revision;security.provenance.accepted_source_revision=row.source.source_revision;
                security.provenance.decision_identity=row.source.decision_identity.clone();security.provenance.accepted_decision_identity=row.source.decision_identity.clone();security.provenance.source_observed_at=now;
            }
        }
        let publication=crate::foundation::admission_authority_publication::AdmissionAuthorityPublicationV1::prepare(&refresh,now).map_err(debug)?;
        let guards = crate::durability::admission_authority_guards::AdmissionGuardStore::from_root(
            h.root.clone(),
        );
        guards.publish(&publication).await.map_err(debug)?;
        source.rows = guards
            .load(&keys)
            .await?
            .into_iter()
            .collect::<Option<Vec<_>>>()
            .ok_or("refreshed current publications")?;
        source.current.character_lease_generation = 2;
        let next = source.appearance_observer_request(
            &crate::gameplay_transport::canonical_uuid(&id(41)),
            now,
        )?;
        let store =
            crate::durability::fresh_admission::FreshAdmissionStore::from_root(h.root.clone());
        assert!(matches!(store.commit(&next).await?,crate::foundation::fresh_admission_durability::FreshAdmissionDurableOutcomeV1::Committed(_)));
        let next_session = crate::foundation::GameSessionId::decode(&id(110)).map_err(debug)?;
        let current = store.current_session(next_session).await?;
        assert_eq!(current.current_character_lease().generation(), 3);
        let next_fence =
            crate::gameplay_transport::item_fence_of(current).ok_or("successor fence")?;
        let actor = {
            let mut runtime = deps.runtime.lock().await;
            let reservation = runtime.reserve_fresh_session(next_session).map_err(debug)?;
            let actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
            runtime
                .initialize_pinned_test_position(
                    actor,
                    MovementLocalPosition {
                        x: 1,
                        y: 0,
                        floor: 7,
                    },
                )
                .map_err(debug)?;
            actor
        };
        deps.initialize_player(&owner, actor, next_session).await;
        let mut next_admitted = crate::gameplay_transport::connection::AdmittedSession {
            game_session_id: next_session,
            runtime_actor: Some(actor),
            item_fence: Some(next_fence),
            ..admitted
        };
        let offline_clock = double_skill_event()?;
        owner.admit_loop_training(&mut next_admitted).await;
        drop(offline_clock);
        assert_eq!(next_admitted.first_entry, FirstEntryOutcome::Positioned);
        let after = h
            .root
            .read_character_build_state(&authority, fence.character_id)
            .await
            .map_err(debug)?;
        let formula = native.training_formula().ok_or("formula")?;
        use crate::domain::character_build::BuildFormula;
        let cumulative = |build: &crate::durability::character_build::DurableBuildState,
                          family: usize| {
            let (level, tries) = build.skills()[family - 1];
            crate::domain::character_build::cumulative_progress(level, tries, 10, |level| {
                formula.required(build.vocation(), family, level)
            })
        };
        assert!(cumulative(&after, 3) >= cumulative(&before, 3) + 300);
        let rates = owner
            .states
            .training
            .config
            .as_ref()
            .ok_or("training rates")?;
        let shielding_gain = 2 * (600 / u64::from(rates.offline_divisors[6]));
        assert!(cumulative(&after, 6) >= cumulative(&before, 6) + shielding_gain);
        let skill: i16 = sqlx::query_scalar("SELECT offline_skill FROM game_character_build_state")
            .fetch_one(&h.pool)
            .await?;
        assert_eq!(skill, -1);
        let stamina: i32 =
            sqlx::query_scalar("SELECT stamina_minutes FROM game_character_build_state")
                .fetch_one(&h.pool)
                .await?;
        assert_eq!(
            stamina, 2341,
            "real successor admission crosses the 39h stamina boundary"
        );
        let committed: (i64, String) = sqlx::query_as(
            "SELECT count(*),max(committed_character_revision)::text FROM game_character_build_receipts WHERE cause='offline_settlement'",
        ).fetch_one(&h.pool).await?;
        assert_eq!(committed.0, 2, "one settlement per admission");
        owner.admit_loop_training(&mut next_admitted).await;
        assert_eq!(next_admitted.first_entry, FirstEntryOutcome::Positioned);
        let replayed: (i64, String) = sqlx::query_as(
            "SELECT count(*),max(committed_character_revision)::text FROM game_character_build_receipts WHERE cause='offline_settlement'",
        ).fetch_one(&h.pool).await?;
        assert_eq!(
            replayed, committed,
            "already committed replay adds no receipt or revision"
        );
        assert_eq!(
            h.root
                .read_character_build_state(&authority, fence.character_id)
                .await
                .map_err(debug)?,
            after
        );
        drop(_clock);
        owner
            .states
            .test_owner_time
            .store(0, std::sync::atomic::Ordering::Relaxed);
        drop(owner);
        drop(authority);
        drop(seal);
        let seal = h.recovery.seal_current().map_err(debug)?;
        let reopened = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let build = h
            .root
            .read_character_build_state(&reopened, fence.character_id)
            .await
            .map_err(debug)?;
        assert_eq!(build, after);
        drop(reopened);
        drop(seal);
        super::stamina::qualify(&h.pool).await?;
        h.cleanup().await
    })
}
