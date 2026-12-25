{
        if periodic_boundary {
            let edge = boundary.ok_or("opening boundary")?;
            periodic_boundary_readback(
                &h, &owner, deps.actor, admitted, schedule, edge,
                matches!(case, ExerciseCase::CancelledReadback),
            ).await?;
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
                use crate::gameplay_transport::loop_training::EXERCISE_SESSION_READ_BARRIER;
                use std::future::{Future, poll_fn};
                use std::sync::atomic::Ordering::Relaxed;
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
                const STAGES: [&str; 5] = [
                    "first readback",
                    "second readback",
                    "session table lock",
                    "blocked session read",
                    "released",
                ];
                let stage = std::sync::atomic::AtomicUsize::new(0);
                let inspect = async {
                    // Let the first checkpoint finish. Stall only the second receipt's
                    // session read, after the checkpoint transaction has committed. The
                    // Character fence read before it never waits: it yields a PostgreSQL
                    // lock after one millisecond (`read_current_gameplay_fence`).
                    barrier.0.notified().await;
                    barrier.1.notify_one();
                    stage.store(1, Relaxed);
                    barrier.0.notified().await;
                    stage.store(2, Relaxed);
                    let mut blocker = h.pool.begin().await?;
                    let pid: i32 = sqlx::query_scalar("SELECT pg_backend_pid()")
                        .fetch_one(&mut *blocker).await?;
                    sqlx::query("LOCK TABLE game_durability_reconnect_sessions IN ACCESS EXCLUSIVE MODE")
                        .execute(&mut *blocker).await?;
                    stage.store(3, Relaxed);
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
                    stage.store(4, Relaxed);
                    blocker.rollback().await?;
                    Ok::<_, sqlx::Error>(position)
                };
                let (stopped, position) = tokio::time::timeout(Duration::from_secs(15), async {
                    let mut stop = std::pin::pin!(EXERCISE_SESSION_READ_BARRIER.scope(Arc::clone(&barrier), stop));
                    let mut inspect = std::pin::pin!(inspect);
                    let position = tokio::select! {
                        biased;
                        position = inspect.as_mut() => position,
                        stopped = stop.as_mut() => {
                            // Once the lock is released, either side may finish first.
                            if STAGES[stage.load(Relaxed)] == "released" {
                                return Ok((stopped, inspect.await));
                            }
                            return Err(format!("Stop ended at the {}: {stopped:?}", STAGES[stage.load(Relaxed)]));
                        }
                    };
                    Ok((stop.await, position))
                }).await.map_err(|_| format!("Stop readback timed out at the {}", STAGES[stage.load(Relaxed)]))??;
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

}
