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
    FastExercise(FastExerciseCase),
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

include!("exercise_scenario.rs");
include!("exercise_fast_pg.rs");
