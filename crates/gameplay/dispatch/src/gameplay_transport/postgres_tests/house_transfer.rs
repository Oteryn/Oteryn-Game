//! HOUSE-TRANSFER-1 exercises the production composition through framed dispatch.
use tokio::io::AsyncReadExt;
use tokio::io::AsyncWriteExt;
use super::house_transfer_fixtures::{
    RecoveryIdentifiers, RecoverySource, TRANSFER_TEST_HOUSE as HOUSE, bytes, drive, drive_frames,
    house_transfer_imbuement_remaining, initialize_transfer_source, prepare_owned_session,
    prepare_transfer_scene, resume_same_session, scalar, seed_house_transfer_imbuement,
};

use super::*;
use crate::foundation::{MessageType, MovementLocalPosition, decode_wire_envelope};
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::{
    ConnectionEnd, FreshAdmissionAuthority, IDLE_LIVENESS, serve_admitted,
};
use oteryn_protocol_oteryn::house_transfer as wire;
use oteryn_protocol_oteryn::{
    ClientCommandValue, CommandStatus, decode_command_result, encode_client_command,
};


#[test]
fn house_transfer_postgres_real_dispatch_entry_exit_recovery_and_fences() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(256 << 20)
        .spawn(|| scenario(false).map_err(|e| e.to_string()))?
        .join()
        .map_err(|_| "House transfer thread panicked")??;
    eprintln!("HOUSE_TRANSFER POSTGRES_CASE_COMPLETED");
    Ok(())
}
#[test]
fn house_handoff_charges_worn_imbuements_without_a_timed_item_postgres() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(256 << 20)
        .spawn(|| scenario(true).map_err(|e| e.to_string()))?
        .join()
        .map_err(|_| "House imbuement transfer thread panicked")??;
    eprintln!("HOUSE_TRANSFER_IMBUEMENT POSTGRES_CASE_COMPLETED");
    Ok(())
}

fn scenario(check_imbuements: bool) -> TestResult {
    let Some(admin) = crate::bestiary_postgres_harness::configured_admin() else {
        return Ok(());
    };
    let rt = crate::bestiary_postgres_harness::runtime()?;
    let h = rt.block_on(Harness::create_with_admission_seed(
        admin,
        "house_transfer_dispatch",
        true,
        false,
    ))?;
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| rt.block_on(case(&h, check_imbuements))));
    let cleanup = rt.block_on(h.cleanup());
    match result {
        Ok(result) => {
            result?;
            cleanup
        }
        Err(panic) => std::panic::resume_unwind(panic),
    }
}
/// NODEBOOT-1: a same-session resume whose PREPARE meets a busy holder waits for it instead
/// of closing once it may have written (the node-boot `same-session resume diverged: Closed`).
#[test]
fn a_same_session_resume_waits_for_a_busy_holder_at_prepare_postgres() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(256 << 20)
        .spawn(|| resume_scenario(false, false, false, false).map_err(|e| e.to_string()))?
        .join()
        .map_err(|_| "busy-holder resume thread panicked")??;
    Ok(())
}
#[test]
fn a_resumed_loss_retries_an_unreadable_history_without_releasing_the_session_postgres()
-> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(256 << 20)
        .spawn(|| resume_scenario(true, false, false, false).map_err(|e| e.to_string()))?
        .join()
        .map_err(|_| "resumed-loss thread panicked")??;
    Ok(())
}
#[test]
fn c08_conditions_postgres_reconnect_preserves_poison_and_haste() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(256 << 20)
        .spawn(|| resume_scenario(false, true, false, false).map_err(|e| e.to_string()))?
        .join()
        .map_err(|_| "condition reconnect thread panicked")??;
    Ok(())
}

#[test]
fn c08_conditions_postgres_reconnect_with_delayed_pre_prepare_reads() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(256 << 20)
        .spawn(|| resume_scenario(false, true, true, false).map_err(|e| e.to_string()))?
        .join()
        .map_err(|_| "delayed condition reconnect thread panicked")??;
    Ok(())
}

#[test]
fn a_same_session_resume_keeps_its_item_fence_when_readback_holder_is_busy_postgres() -> TestResult
{
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(256 << 20)
        .spawn(|| resume_scenario(false, false, false, true).map_err(|e| e.to_string()))?
        .join()
        .map_err(|_| "resume readback thread panicked")??;
    Ok(())
}

fn resume_scenario(
    history_read_fails: bool,
    conditions: bool,
    delayed_reads: bool,
    delayed_readback: bool,
) -> TestResult {
    let Some(admin) = crate::bestiary_postgres_harness::configured_admin() else {
        return Ok(());
    };
    let rt = crate::bestiary_postgres_harness::runtime()?;
    let h = rt.block_on(Harness::create_with_admission_seed(
        admin,
        "resume_busy_holder",
        true,
        false,
    ))?;
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        rt.block_on(resume_case(
            &h,
            history_read_fails,
            conditions,
            delayed_reads,
            delayed_readback,
        ))
    }));
    let cleanup = rt.block_on(h.cleanup());
    match result {
        Ok(result) => {
            result?;
            cleanup
        }
        Err(panic) => std::panic::resume_unwind(panic),
    }
}
/// Drive the real resume until it is pending at the signalled boundary, with a deadline.
async fn wait_for_resume_barrier(
    mut resume: std::pin::Pin<&mut impl std::future::Future<Output = TestResult<AdmittedSession>>>,
    signal: &tokio::sync::Notify,
) -> TestResult {
    let mut notified = std::pin::pin!(signal.notified());
    tokio::time::timeout(
        std::time::Duration::from_secs(10),
        std::future::poll_fn(|cx| {
            use std::future::Future;
            use std::task::Poll;
            if let Poll::Ready(early) = resume.as_mut().poll(cx) {
                return Poll::Ready(Err(format!("resume ended before barrier: {early:?}")));
            }
            notified.as_mut().poll(cx).map(Ok)
        }),
    )
    .await
    .map_err(|_| "resume did not reach barrier before deadline")??;
    Ok(())
}

async fn resume_case(
    h: &Harness,
    history_read_fails: bool,
    conditions: bool,
    delayed_reads: bool,
    delayed_readback: bool,
) -> TestResult {
    let recovery_source = RecoverySource::start(h).await?;
    prepare_owned_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let deps = Dependencies::new()?;
    let mut owner = deps.owner(h, &authority);
    owner.evidence = &recovery_source.evidence;
    deps.initialize(&owner).await;
    owner
        .runtime
        .lock()
        .await
        .initialize_first_entry_position(deps.actor)
        .map_err(debug)?;
    let (current, _) = FreshAdmissionStore::from_root(h.root.clone())
        .current_session_at(deps.admitted.game_session_id)
        .await?;
    let mut admitted = deps.admitted;
    admitted.first_entry = FirstEntryOutcome::Positioned;
    admitted.item_fence = crate::gameplay_transport::item_fence_of(current);
    deps.bind_lease(admitted.item_fence.ok_or("source session fence")?).await?;
    let supported = if delayed_readback {
        oteryn_protocol_oteryn::logout::CAPABILITY_LOGOUT_V1
    } else {
        wire::CAPABILITY_HOUSE_TRANSFER_V1
    };
    let mut supported_capabilities = vec![supported, 67];
    supported_capabilities.sort_unstable();
    admitted.continuity.selected_capabilities =
        crate::gameplay_transport::connection::fresh_capability_selection(
            &owner,
            &supported_capabilities,
        )
        .await
        .ok_or("selection")?;
    assert!(admitted.continuity.selected_capabilities.contains(67));
    assert!(
        !owner
            .required_capabilities
            .authenticate_support(&supported_capabilities)
            .map_err(debug)?
            .selected()
            .contains(67),
        "exercise a mechanic outside the immutable boot offer"
    );
    let before_conditions = if conditions {
        Some(install_reconnect_conditions(&owner, &deps).await?)
    } else {
        None
    };
    owner.states.command_ingress.admit(admitted.game_session_id);
    // The served connection ends at once; its loss is recorded as the listener records it.
    let (mut server, client) = tokio::io::duplex(1 << 20);
    drop(client);
    let admitted = match serve_admitted(&mut server, admitted, &owner, IDLE_LIVENESS).await {
        ConnectionEnd::AdmittedThenDisconnected(s) | ConnectionEnd::AdmittedThenClosed(s, _) => s,
        end => return Err(format!("served end: {end:?}").into()),
    };
    assert_eq!(
        owner
            .lose_control_for_cause(admitted, std::time::Duration::ZERO, None)
            .await,
        crate::gameplay_transport::connection::ControlLossResult::Recorded
    );
    let token = RecoverySource::token(7)?;
    let barrier = std::sync::Arc::new(crate::gameplay_transport::resume::PrepareTestBarrier {
        delay: delayed_reads,
        pause_before_prepare: true,
        readback: delayed_readback,
        ..Default::default()
    });
    let readback_retry =
        std::sync::Arc::new((tokio::sync::Notify::new(), tokio::sync::Notify::new()));
    let mut resume = std::pin::pin!(
        crate::gameplay_transport::logout::DURABILITY_RETRY_BARRIER.scope(
            (
                "resume_item_fence",
                std::cell::Cell::new(delayed_readback.then(|| readback_retry.clone())),
            ),
            crate::gameplay_transport::resume::PREPARE_TEST_BARRIER.scope(
                barrier.clone(),
                resume_same_session(
                    &owner,
                    admitted.game_session_id,
                    &token,
                    10,
                    &supported_capabilities
                )
            )
        )
    );
    if delayed_reads {
        wait_for_resume_barrier(resume.as_mut(), &barrier.entered).await?;
        // Keep a real root pass pending across the entire former 500 ms barrier.
        // This is the regression's injected delay, never the readiness condition.
        if let Ok(early) =
            tokio::time::timeout(std::time::Duration::from_millis(500), resume.as_mut()).await
        {
            return Err(format!("resume ended during delayed read: {early:?}").into());
        }
        barrier.release.notify_one();
    }
    // Wait for every pre-PREPARE read to return the holder before injecting contention.
    wait_for_resume_barrier(resume.as_mut(), &barrier.preparing).await?;
    let busy = hold_holder(&h.root, std::time::Duration::from_millis(300)).await?;
    barrier.release.notify_one();
    if delayed_readback {
        wait_for_resume_barrier(resume.as_mut(), &barrier.committed).await?;
        h.root.await_ready().await?;
        let held = crate::gameplay_transport::fixture_checkout(h.root.checkout_semantic_pass())?;
        barrier.readback_release.notify_one();
        wait_for_resume_barrier(resume.as_mut(), &readback_retry.0).await?;
        held.run(|_, _| Box::pin(async { Ok(()) })).await?;
        h.root.await_ready().await?;
        readback_retry.1.notify_one();
    }
    let resumed = resume.await;
    busy.await??;
    let mut resumed = resumed?;
    assert_eq!(resumed.game_session_id, admitted.game_session_id);
    assert_eq!(resumed.continuity.connection_generation, 2);
    assert_eq!(
        resumed.continuity.selected_capabilities, admitted.continuity.selected_capabilities,
        "resume retains dynamically offered mechanics without widening or dropping them"
    );
    if delayed_readback {
        // Even an unregistered command must receive its ordered refusal. It traverses
        // the same retained-NPC reconciliation that precedes the node seam's step.
        let frame = encode_client_command(
            resumed.continuity.connection_generation,
            &ClientCommandValue {
                command_id: resumed.continuity.next_command_id,
                command_type: 999,
                payload: &[],
            },
        )
        .map_err(debug)?;
        let (mut server, mut client) = tokio::io::duplex(1 << 20);
        client
            .write_all(&(frame.len() as u32).to_be_bytes())
            .await?;
        client.write_all(&frame).await?;
        client.shutdown().await?;
        let before = resumed.continuity.server_sequence;
        resumed = match serve_admitted(&mut server, resumed, &owner, IDLE_LIVENESS).await {
            ConnectionEnd::AdmittedThenDisconnected(next) => next,
            end => return Err(format!("resumed command end: {end:?}").into()),
        };
        assert_eq!(
            resumed.continuity.server_sequence,
            before + 1,
            "first resumed command disconnected before its result"
        );
        // Serving can finish while its last pass is still returning the holder.
        h.root.await_ready().await?;
    }
    assert!(
        resumed.item_fence.is_some(),
        "committed resume lost its current item fence"
    );
    if let Some(before) = before_conditions {
        assert_eq!(resumed.runtime_actor, Some(deps.actor));
        let runtime = owner.runtime.lock().await;
        let states = owner.states.spell_states.lock().await;
        let after = states
            .get(&runtime, deps.actor, resumed.game_session_id)
            .ok_or("resumed condition state")?;
        assert_eq!(
            after.owned_conditions(),
            &before,
            "reconnect keeps definition, provenance, sequence, remaining damage and tick clock"
        );
    }
    let (current, _) = FreshAdmissionStore::from_root(h.root.clone())
        .current_session_at(admitted.game_session_id)
        .await?;
    assert_eq!(
        current.session_state(),
        crate::foundation::GameSessionState::Active
    );
    if history_read_fails {
        let store = FreshAdmissionStore::from_root(h.root.clone());
        let held = crate::gameplay_transport::fixture_checkout(h.root.checkout_semantic_pass())?;
        assert!(matches!(
            store.resumed_history(resumed.game_session_id).await,
            Err(crate::durability::DurabilityError::RootNotReady)
        ));
        held.run(|_, _| Box::pin(async { Ok(()) })).await?;
        assert!(
            store
                .resumed_history(resumed.game_session_id)
                .await?
                .is_some()
        );
        // Inject a recoverable read failure only at the retained-history boundary.
        // Current-session reads and relation fencing remain available.
        sqlx::query("REVOKE SELECT ON game_durability_admission_lifecycle_receipts FROM oteryn_game_runtime")
            .execute(&h.pool).await?;
        crate::gameplay_transport::fixture_checkout(h.root.checkout_semantic_pass())?
            .run(|holder, _| {
                Box::pin(async move {
                    sqlx::query("SET ROLE oteryn_game_runtime")
                        .execute(&mut **holder)
                        .await?;
                    Ok(())
                })
            })
            .await?;
        assert_eq!(
            store.current_session(resumed.game_session_id).await?,
            current
        );
        assert!(
            store
                .resumed_history(resumed.game_session_id)
                .await
                .is_err()
        );
        let loss = owner
            .lose_control_for_cause(resumed, std::time::Duration::ZERO, None)
            .await;
        sqlx::query(
            "GRANT SELECT ON game_durability_admission_lifecycle_receipts TO oteryn_game_runtime",
        )
        .execute(&h.pool)
        .await?;
        assert_eq!(
            loss,
            crate::gameplay_transport::connection::ControlLossResult::Unknown,
            "unavailable history must be retried, not treated as invalid history"
        );
        assert_eq!(
            store.current_session(resumed.game_session_id).await?,
            current
        );
    }
    if delayed_readback {
        h.root.await_ready().await?;
    }
    assert_eq!(
        owner
            .lose_control_for_cause(resumed, std::time::Duration::ZERO, None)
            .await,
        crate::gameplay_transport::connection::ControlLossResult::Recorded,
        "a resumed connection must open its next reconnect window"
    );
    Ok(())
}
async fn install_reconnect_conditions(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    deps: &Dependencies,
) -> TestResult<oteryn_gameplay_foundation::foundation::condition::ConditionStore<String>> {
    use oteryn_gameplay_domain::domain::condition::{ConditionValues, DotElement, SpeedRange};
    use oteryn_gameplay_foundation::foundation::condition::{
        ApplicationFacts, ConditionDefinition,
    };
    use oteryn_simulation_determinism::{DecisionOccurrenceId, GameplayDecisionRoot};
    // Synthetic condition magnitudes isolate lifetime from combat/content balance. The
    // framed ClientResume below drives the real PostgreSQL reconnect owner unchanged.
    let definitions = [
        ConditionDefinition::new(
            "fixture:reconnect.poison",
            1,
            ConditionValues::DamageOverTime {
                element: DotElement::Poison,
                total_min: 100,
                total_max: 100,
                per_tick: 5,
                interval_ms: 5_000,
                delayed: true,
            },
        )
        .ok_or("poison fixture")?,
        ConditionDefinition::new(
            "fixture:reconnect.haste",
            1,
            ConditionValues::Speed {
                paralysis: false,
                range: SpeedRange {
                    a_min: 1000,
                    b_min: 100_000,
                    a_max: 1000,
                    b_max: 100_000,
                },
                duration_ms: 60_000,
            },
        )
        .ok_or("haste fixture")?,
    ];
    let runtime = owner.runtime.lock().await;
    let mut states = owner.states.spell_states.lock().await;
    let state = states
        .get(&runtime, deps.actor, deps.admitted.game_session_id)
        .ok_or("condition fixture state")?;
    let root = GameplayDecisionRoot::from_bytes([7; 32]);
    let next = state
        .stage_owned_test_conditions(
            &definitions,
            &ApplicationFacts {
                now: owner.owner_now().get(),
                base_speed: 220,
                mana_shield_capacity: 0,
                target_reentry_protected: false,
                source_reentry_protected: false,
                target_is_player: true,
                decision_root: &root,
                occurrence: DecisionOccurrenceId::from_bytes([7; 16]),
            },
        )
        .ok_or("condition fixture stage")?;
    assert_eq!(next.owned_conditions().instances().len(), 2);
    let snapshot = next.owned_conditions().clone();
    assert!(states.commit(&runtime, deps.actor, deps.admitted.game_session_id, next));
    Ok(snapshot)
}

async fn case(h: &Harness, check_imbuements: bool) -> TestResult {
    let recovery_source = RecoverySource::start(h).await?;
    prepare_owned_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let (controller, cells, deps) = prepare_transfer_scene(h).await?;
    let generation = controller.active().ok_or("active native generation")?;
    let mut owner = deps.owner(h, &authority);
    owner.active_generation = Some(generation);
    owner.movement_cells = (&cells).into();
    owner.evidence = &recovery_source.evidence;
    let admitted = initialize_transfer_source(h, &owner, &deps, cells.scope().generation_digest).await?;
    if !check_imbuements {
        let mut tx = h.pool.begin().await?;
        sqlx::query("SET LOCAL session_replication_role=replica")
            .execute(&mut *tx)
            .await?;
        sqlx::query("INSERT INTO game_character_build_state (character_id,vocation,magic_level,mana_spent,fist_level,fist_tries,club_level,club_tries,sword_level,sword_tries,axe_level,axe_tries,distance_level,distance_tries,shielding_level,shielding_tries,fishing_level,fishing_tries,committed_character_revision,last_build_occurrence_id) VALUES (encode($1,'hex')::uuid,'paladin',0,0,10,0,10,0,100,0,10,0,10,0,100,0,10,0,2,encode($2,'hex')::uuid)")
            .bind(id(41).as_slice()).bind(id(30).as_slice()).execute(&mut *tx).await?;
        sqlx::query("UPDATE game_character_roots SET character_revision=2 WHERE character_id=encode($1,'hex')::uuid")
            .bind(id(41).as_slice()).execute(&mut *tx).await?;
        sqlx::query("INSERT INTO game_account_loyalty_projections(account_id,loyalty_points,platform_revision) VALUES (encode($1,'hex')::uuid,3600,1)")
            .bind(id(40).as_slice()).execute(&mut *tx).await?;
        tx.commit().await?;
    }
    let source = admitted;
    let mut unsupported = source;
    unsupported.continuity.selected_capabilities =
        SelectedCapabilities::select(owner.offered_capabilities(), &[]).ok_or("empty selection")?;
    let (_, status, payload) = drive(&owner, unsupported, false)
        .await
        .map_err(|error| format!("House unsupported selection: {error}"))?;
    assert_eq!(status, CommandStatus::Rejected);
    assert_eq!(
        wire::decode_house_transfer_refusal(&payload),
        Some(wire::HouseTransferRefusal::CapabilityRequired)
    );
    // Each stale value changes just one expected generation and leaves native facts live.
    for field in 0..3 {
        let mut fresh = deps.owner(h, &authority);
        fresh.movement_cells = (&cells).into();
        fresh.evidence = &recovery_source.evidence;
        let mut stale = source;
        let fence = stale.item_fence.as_mut().ok_or("fence")?;
        match field {
            0 => {
                fence.connection_generation =
                    crate::foundation::ConnectionGeneration::new(2).map_err(debug)?
            }
            1 => fence.character_lease_generation += 1,
            _ => {
                fence.scope_ownership_generation =
                    crate::foundation::ScopeOwnershipGeneration::new(2).map_err(debug)?
            }
        }
        if field == 0 {
            let (end, output) = drive_frames(&fresh, stale, false)
                .await
                .map_err(|error| format!("House stale connection generation: {error}"))?;
            let ConnectionEnd::AdmittedThenControlLost(ended) = end else {
                return Err(format!("House stale connection generation: {end:?}").into());
            };
            assert_eq!(ended.game_session_id, source.game_session_id);
            assert_eq!(
                ended.continuity.next_command_id, source.continuity.next_command_id,
                "a stale connection generation must not consume a command ordinal"
            );
            let mut frames = output.as_slice();
            while !frames.is_empty() {
                let frame = crate::gameplay_transport::tcp_tls::read_frame(&mut frames).await?;
                let envelope = decode_wire_envelope(&frame).map_err(debug)?;
                assert_ne!(
                    envelope.message_type(),
                    MessageType::CommandResult,
                    "control loss must not write a transfer reply"
                );
            }
            assert!(
                fresh
                    .session_commands()
                    .is_some_and(|commands| commands.resumable(&ended)),
                "control loss must not leave a command ordinal reserved"
            );
        } else {
            let (_, status, payload) = drive(&fresh, stale, false)
                .await
                .map_err(|error| format!("House stale fence field {field}: {error}"))?;
            assert_eq!(status, CommandStatus::Rejected);
            assert_eq!(
                wire::decode_house_transfer_refusal(&payload),
                Some(wire::HouseTransferRefusal::Unavailable)
            );
        }
        let writes: (i64, i64) = sqlx::query_as(
            "SELECT (SELECT count(*) FROM game_house_transfer_receipts),
                    (SELECT count(*) FROM game_house_scope_handoffs)",
        )
        .fetch_one(&h.pool)
        .await?;
        assert_eq!(
            writes,
            (0, 0),
            "House stale fence field {field} wrote transfer state"
        );
    }
    // Use a new command directory for the valid source after the refused commands.
    drop(owner);
    let mut owner = deps.owner(h, &authority);
    owner.movement_cells = (&cells).into();
    owner.evidence = &recovery_source.evidence;
    if check_imbuements {
    owner.active_generation = Some(generation);
    seed_house_transfer_imbuement(h).await?;
    let source_fence = owner.current_quest_fence(admitted.game_session_id).await
        .map_err(|()| "source gameplay fence")?.ok_or("source gameplay fence")?;
    let permit = owner.optional_spell_lane_permit().await.ok_or("source spell lane")?;
    assert!(owner.checkpoint_imbuement_equipment(deps.actor, admitted.game_session_id, source_fence).await);
    drop(permit);
    owner.clock_origin -= std::time::Duration::from_secs(2);
    }
    let (inside, status, ack) = drive(&owner, admitted, false)
        .await
        .map_err(|error| format!("House current source entry: {error}"))?;
    assert_eq!(status, CommandStatus::Accepted);
    assert!(!ack.is_empty());
    assert_ne!(inside.game_session_id, source.game_session_id);
    let state = owner
        .runtime
        .lock()
        .await
        .house_actor_state(deps.actor, inside.game_session_id)
        .map_err(debug)?;
    assert_eq!(state.house, HOUSE);
    assert_eq!(state.lease.generation(), 3);
    assert!(
        owner
            .runtime
            .lock()
            .await
            .read_actor_position(deps.actor)
            .is_err()
    );
    let after_entry = if check_imbuements {
    let after_entry = house_transfer_imbuement_remaining(h).await?;
    assert!(after_entry < 72_000_000, "entry must charge a worn imbuement without an ordinary timed item");
    assert!(owner.states.timed_items.imbuement_clocks().contains_key(&inside.game_session_id));
    owner.clock_origin -= std::time::Duration::from_secs(2);
        Some(after_entry)
    } else {
        None
    };
    let (outside, status, ack) = drive(&owner, inside, true)
        .await
        .map_err(|error| format!("House current destination exit: {error}"))?;
    assert_eq!(status, CommandStatus::Accepted);
    assert!(!ack.is_empty());
    assert_eq!(
        outside
            .item_fence
            .ok_or("exit fence")?
            .character_lease_generation,
        4
    );
    if let Some(after_entry) = after_entry {
    assert!(house_transfer_imbuement_remaining(h).await? < after_entry, "exit must charge time spent in the House");
    assert!(owner.states.timed_items.imbuement_clocks().contains_key(&outside.game_session_id));
        return Ok(());
    }
    assert_eq!(outside.channel_id, source.channel_id);
    let runtime = owner.runtime.lock().await;
    assert_eq!(
        runtime
            .read_actor_position(deps.actor)
            .map_err(debug)?
            .position(),
        MovementLocalPosition {
            x: 32309,
            y: 32805,
            floor: 7
        }
    );
    assert!(
        runtime
            .house_actor_state(deps.actor, inside.game_session_id)
            .is_err()
    );
    drop(runtime);
    let rows: i64 =
        sqlx::query_scalar("SELECT count(*) FROM game_house_transfer_receipts WHERE state=2")
            .fetch_one(&h.pool)
            .await?;
    assert_eq!(rows, 2);
    // A fresh entry check cannot authorize a controller after a lock wait.
    let candidate = h.root.house_transfer_recovery(source.game_session_id).await.map_err(debug)?.ok_or("current house-exit recovery")?;
    assert!(candidate.ack.house.is_none());
    let credential = RecoverySource::token(250)?;
    let kid = crate::foundation::fnd04_verifier::fresh_grant_signing_key_id(&credential).ok_or("recovery key")?;
    recovery_source.evidence.refresh_recovery(&h.root,&h.node,&candidate.current.account_id,&kid).await.map_err(debug)?;
    let subject = crate::durability::recovery_evidence_composition::RecoveryEvidenceSubject::new(&candidate.current.account_id,&kid).map_err(debug)?;
    let facts=h.root.verify_registered_recovery(&h.node,&subject,&credential,&candidate.current).await.map_err(debug)?.map_err(debug)?;
    let before: i64=sqlx::query_scalar("SELECT count(*) FROM game_durability_recovery_grant_consumptions").fetch_one(&h.pool).await?;
    let clock=super::security_revocation_fixtures::RecoveryExpiryClock::install(h,facts.verified_at()).await?;
    let expired=h.root.recover_house_transfer(&authority,&h.node,candidate.with_security_revocation_freshness(true),facts,
        crate::foundation::AuthenticatedTransportRefV1::decode(&[250;16]).map_err(debug)?,clock.check.clone()).await;
    clock.finish(h).await?;
    assert!(matches!(expired,Err(crate::durability::DurabilityError::Unavailable)),"expired house recovery must not issue control");
    let after: i64=sqlx::query_scalar("SELECT count(*) FROM game_durability_recovery_grant_consumptions").fetch_one(&h.pool).await?;
    assert_eq!(after,before,"expired recovery must not consume its grant");
    let pending = lose_ack(&owner, outside, false).await?;
    assert_ne!(pending.game_session_id, outside.game_session_id);
    let generations: Vec<(Option<String>,bool)>=sqlx::query_as("SELECT admission_security_generation::text,security_revoked FROM game_durability_reconnect_sessions WHERE account_id=encode($1,'hex')::uuid ORDER BY character_lease_generation")
        .bind(super::fixture::id(40).as_slice()).fetch_all(&h.pool).await?;
    assert!(generations.len()>=4,"real house entry/exit and another entry must all have successors");
    assert!(generations.iter().all(|(generation,revoked)|generation.as_deref()==Some("1") && !revoked),"every house successor inherits the original admission generation");

    assert_eq!(
        pending
            .item_fence
            .ok_or("lost ack fence")?
            .character_lease_generation,
        5
    );
    drop(owner);
    // Lose both the connection directory and the entire carrier. The current
    // same-node assignment remains authoritative; replaced assignments refuse.
    let pin = deps.runtime.lock().await.content_pin().clone();
    *deps.runtime.lock().await = ChannelRuntimeV1::from_committed_assignment(
        source.world_id,
        source.channel_id,
        h.node.fact().node_id(),
        h.node.fact().registration_revision(),
        1,
        1,
        "runtime-scope-assignment:1",
        2,
        pin,
    )
    .map_err(debug)?;
    let mut restarted = deps.owner(h, &authority);
    restarted.active_generation = Some(generation);
    restarted.movement_cells = (&cells).into();
    restarted.evidence = &recovery_source.evidence;
    let token = RecoverySource::token(7)?;
    assert!(
        resume_transfer(&restarted, source.game_session_id, "invalid", 10)
            .await
            .is_err()
    );
    // NODEBOOT-1: a resume whose first read, its receipt, meets a busy holder retries it
    // instead of closing.
    let busy = hold_holder(restarted.root, std::time::Duration::from_millis(300)).await?;
    let recovered = resume_transfer(&restarted, source.game_session_id, &token, 10)
        .await
        .map_err(|e| format!("first House recovery: {e}"))?;
    busy.await??;
    let replayed = resume_transfer(&restarted, source.game_session_id, &token, 10)
        .await
        .map_err(|e| format!("House recovery replay: {e}"))?;
    assert_eq!(replayed.game_session_id, recovered.game_session_id);
    assert_eq!(replayed.runtime_actor, recovered.runtime_actor);
    assert_eq!(replayed.continuity.connection_generation, 2);
    assert!(
        resume_transfer(&restarted, source.game_session_id, &token, 11)
            .await
            .is_err()
    );
    assert_eq!(recovered.game_session_id, pending.game_session_id);
    assert_eq!(recovered.continuity.connection_generation, 2);
    let recovered_actor = recovered.runtime_actor.ok_or("recovered actor")?;
    let native = restarted
        .runtime
        .lock()
        .await
        .house_actor_state(recovered_actor, recovered.game_session_id)
        .map_err(debug)?;
    assert_eq!(native.lease.generation(), 5);
    assert!(
        restarted
            .runtime
            .lock()
            .await
            .positioned_actor_census()
            .map_err(debug)?
            .is_empty()
    );
    let marker_fence = recovered.item_fence.ok_or("recovered House fence")?;
    let marker_transport = recovered.controller.ok_or("recovered controller")?.transport;
    let (marker, stalled) = crate::durability::with_stalled_commit_response(
        h.root.note_house_transfer_input(&h.node, marker_fence, marker_transport),
    )
    .await;
    assert!(stalled, "the first-input marker must reach COMMIT");
    assert!(matches!(marker, Err(crate::durability::DurabilityError::CommitOutcomeUnknown)));
    super::maintain_ready(&h.root).await?;
    let armed = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true));
    let unreadable = crate::durability::with_commit_transport_loss(
        std::sync::Arc::clone(&armed),
        h.root.house_transfer_recovery(recovered.game_session_id),
    )
    .await;
    assert!(unreadable.is_err());
    assert!(!armed.load(std::sync::atomic::Ordering::Acquire));
    super::maintain_ready(&h.root).await?;
    assert!(
        h.root.house_transfer_recovery(recovered.game_session_id)
            .await?.ok_or("retained first-input marker")?.started
    );
    let house_skills = if check_imbuements {
        None
    } else {
        let runtime = restarted.runtime.lock().await;
        restarted
            .states
            .spell_states
            .lock()
            .await
            .house_state_mut(
                &runtime,
                recovered_actor,
                recovered.game_session_id,
                recovered.item_fence.ok_or("House fence")?,
            )
            .ok_or("restored House spell state")?
            .swing_skills(2, restarted.owner_now().get())
            .flatten()
    };
    let (used, status, _) = drive(&restarted, recovered, false).await?;
    assert_eq!(status, CommandStatus::Rejected);
    let later_token = RecoverySource::token(9)?;
    assert!(
        resume_transfer(&restarted, recovered.game_session_id, &later_token, 12)
            .await
            .is_err()
    );
    let pending_exit = lose_ack(&restarted, used, true).await?;
    assert_eq!(
        pending_exit
            .item_fence
            .ok_or("exit fence")?
            .character_lease_generation,
        6
    );
    drop(restarted);
    let pin = deps.runtime.lock().await.content_pin().clone();
    *deps.runtime.lock().await = ChannelRuntimeV1::from_committed_assignment(
        source.world_id,
        source.channel_id,
        h.node.fact().node_id(),
        h.node.fact().registration_revision(),
        1,
        1,
        "runtime-scope-assignment:1",
        2,
        pin,
    )
    .map_err(debug)?;
    let mut restarted = deps.owner(h, &authority);
    restarted.active_generation = Some(generation);
    restarted.movement_cells = (&cells).into();
    restarted.evidence = &recovery_source.evidence;
    let token = RecoverySource::token(8)?;
    let after = resume_transfer(&restarted, source.game_session_id, &token, 11)
        .await
        .map_err(|e| format!("Channel exit recovery: {e}"))?;
    assert_eq!(after.game_session_id, pending_exit.game_session_id);
    assert_eq!(after.continuity.connection_generation, 2);
    assert_eq!(
        after
            .item_fence
            .ok_or("exit fence")?
            .character_lease_generation,
        6
    );
    let runtime = restarted.runtime.lock().await;
    assert_eq!(runtime.positioned_actor_census().map_err(debug)?.len(), 1);
    assert_eq!(
        runtime
            .read_actor_position(after.runtime_actor.ok_or("outside actor")?)
            .map_err(debug)?
            .position(),
        MovementLocalPosition {
            x: 32309,
            y: 32805,
            floor: 7
        }
    );
    if !check_imbuements {
        let channel_skills = restarted
            .states
            .spell_states
            .lock()
            .await
            .get(
                &runtime,
                after.runtime_actor.ok_or("outside actor")?,
                after.game_session_id,
            )
            .ok_or("cold Channel spell state")?
            .swing_skills(2, restarted.owner_now().get())
            .flatten();
        let expected = Some(crate::spell::cast::SwingSkills {
            attack: 102,
            shielding: 104,
        });
        assert_eq!(
            (house_skills, channel_skills),
            (expected, expected),
            "both cold restore paths install fenced combat loyalty"
        );
    }
    drop(runtime);
    let rows: i64 =
        sqlx::query_scalar("SELECT count(*) FROM game_house_transfer_receipts WHERE state=2")
            .fetch_one(&h.pool)
            .await?;
    assert_eq!(rows, 4);
    let live: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_durability_reconnect_sessions WHERE session_state IN (1,2)",
    )
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(live, 1);
    let consumed: i64 =
        sqlx::query_scalar("SELECT count(*) FROM game_durability_recovery_grant_consumptions")
            .fetch_one(&h.pool)
            .await?;
    assert_eq!(consumed, 2);
    Ok(())
}
struct DroppedAck {
    io: tokio::io::DuplexStream,
    dropped: bool,
}
impl tokio::io::AsyncRead for DroppedAck {
    fn poll_read(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
        buf: &mut tokio::io::ReadBuf<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        std::pin::Pin::new(&mut self.io).poll_read(cx, buf)
    }
}
impl tokio::io::AsyncWrite for DroppedAck {
    fn poll_write(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
        buf: &[u8],
    ) -> std::task::Poll<std::io::Result<usize>> {
        if decode_wire_envelope(buf).is_ok_and(|e| {
            e.message_type() == MessageType::CommandResult
                && decode_command_result(e.payload())
                    .is_ok_and(|r| r.status == CommandStatus::Accepted && !r.payload.is_empty())
        }) {
            self.dropped = true;
            return std::task::Poll::Ready(Err(std::io::ErrorKind::BrokenPipe.into()));
        }
        std::pin::Pin::new(&mut self.io).poll_write(cx, buf)
    }
    fn poll_flush(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        std::pin::Pin::new(&mut self.io).poll_flush(cx)
    }
    fn poll_shutdown(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        std::pin::Pin::new(&mut self.io).poll_shutdown(cx)
    }
}
async fn lose_ack(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    exit: bool,
) -> TestResult<AdmittedSession> {
    let mut body = vec![8, if exit { 2 } else { 1 }, 18, HOUSE.len() as u8];
    body.extend_from_slice(HOUSE.as_bytes());
    let frame = encode_client_command(
        admitted.continuity.connection_generation,
        &ClientCommandValue {
            command_id: admitted.continuity.next_command_id,
            command_type: wire::COMMAND_TYPE_HOUSE_TRANSFER,
            payload: &body,
        },
    )
    .map_err(debug)?;
    let (server, mut client) = tokio::io::duplex(1 << 20);
    let mut server = DroppedAck {
        io: server,
        dropped: false,
    };
    client
        .write_all(&(frame.len() as u32).to_be_bytes())
        .await?;
    client.write_all(&frame).await?;
    client.shutdown().await?;
    let ended = serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS).await;
    assert!(
        server.dropped,
        "the transfer must commit before its ack is lost"
    );
    match ended {
        ConnectionEnd::AdmittedThenDisconnected(current) => Ok(current),
        _ => Err(format!("lost ack end {ended:?}").into()),
    }
}
/// Takes an observed ready holder and keeps it for `hold` in a semantic pass.
async fn hold_holder(
    root: &crate::durability::DurabilityRoot,
    hold: std::time::Duration,
) -> TestResult<tokio::task::JoinHandle<Result<(), crate::durability::DurabilityError>>> {
    root.await_ready().await?;
    let pass = crate::gameplay_transport::fixture_checkout(root.checkout_semantic_pass()).map_err(debug)?;
    Ok(tokio::spawn(pass.run(move |_holder, _deadline| {
        Box::pin(async move {
            tokio::time::sleep(hold).await;
            Ok(())
        })
    })))
}
async fn resume_transfer(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    source: crate::foundation::GameSessionId,
    token: &str,
    transport: u8,
) -> TestResult<AdmittedSession> {
    let mut body = Vec::new();
    bytes(&mut body, 1, source.as_bytes());
    bytes(&mut body, 2, token.as_bytes());
    // last_applied_server_sequence is explicitly present, including zero.
    body.extend([24, 0]);
    scalar(&mut body, 4, 1);
    scalar(&mut body, 5, 1);
    scalar(&mut body, 6, 1);
    scalar(&mut body, 7, 86);
    bytes(&mut body, 8, b"house-transfer-test");
    let mut frame = vec![8, MessageType::ClientResume as u8];
    bytes(&mut frame, 4, &body);
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let admitted = crate::gameplay_transport::connection::admit_frame(
        &mut server,
        &frame,
        owner,
        &RecoveryIdentifiers(transport),
    )
    .await
    .map_err(|e| format!("House recovery {e:?}"))?;
    drop(server);
    let mut output = Vec::new();
    client.read_to_end(&mut output).await?;
    let mut at = 0;
    let mut messages = Vec::new();
    while at < output.len() {
        let n = u32::from_be_bytes(output[at..at + 4].try_into()?) as usize;
        let envelope = decode_wire_envelope(&output[at + 4..at + 4 + n]).map_err(debug)?;
        at += 4 + n;
        messages.push(envelope.message_type());
        if envelope.message_type() == MessageType::CommandResult {
            let ack = decode_command_result(envelope.payload()).map_err(debug)?;
            assert_eq!(ack.status, CommandStatus::Accepted);
            assert!(!ack.payload.is_empty());
            let receipt = owner
                .root
                .house_transfer_recovery(admitted.game_session_id)
                .await?
                .ok_or("missing receipt")?;
            assert_eq!(receipt.ack.world, *admitted.world_id.as_bytes());
            assert_eq!(receipt.ack.channel, *admitted.channel_id.as_bytes());
            let mut expected = receipt.ack;
            expected.connection_generation = admitted.continuity.connection_generation;
            assert_eq!(
                ack.payload,
                wire::encode_house_transfer_ack(&expected).map_err(debug)?
            );
        }
    }
    assert_eq!(
        messages,
        vec![
            MessageType::ServerResumeAccepted,
            MessageType::CommandResult
        ]
    );
    Ok(admitted)
}


#[test]
fn c08_conditions_postgres_logout_fresh_login_preserves_poison_haste_regeneration() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let started = std::time::Instant::now();
    eprintln!("C08_LOGOUT_LOGIN POSTGRES_CASE_STARTED");
    let result = std::thread::Builder::new()
        .stack_size(256 << 20)
        .spawn(|| c08_logout_scenario().map_err(|e| e.to_string()))?
        .join()
        .map_err(|_| "C08 logout/login thread panicked");
    eprintln!(
        "C08_LOGOUT_LOGIN POSTGRES_CASE_FINISHED duration={:.3}s",
        started.elapsed().as_secs_f64()
    );
    result??;
    eprintln!("C08_LOGOUT_LOGIN POSTGRES_CASE_COMPLETED");
    Ok(())
}

fn c08_logout_scenario() -> TestResult {
    let admin = crate::bestiary_postgres_harness::configured_admin().ok_or("PG route required")?;
    let rt = crate::bestiary_postgres_harness::runtime()?;
    let h = rt.block_on(Harness::create_with_admission_seed(
        admin,
        "c08_logout_login",
        true,
        false,
    ))?;
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        rt.block_on(c08_logout_case(&h))
    }));
    let cleanup = rt.block_on(h.cleanup());
    match result {
        Ok(result) => {
            result?;
            cleanup
        }
        Err(panic) => std::panic::resume_unwind(panic),
    }
}

async fn c08_logout_case(h: &Harness) -> TestResult {
    use oteryn_gameplay_domain::domain::condition::ConditionValues;
    use oteryn_gameplay_foundation::foundation::condition::{
        ApplicationFacts, ConditionDefinition, TickFacts,
    };
    use oteryn_simulation_determinism::{DecisionOccurrenceId, GameplayDecisionRoot};
    let recovery = RecoverySource::start(h).await?;
    prepare_owned_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let deps = Dependencies::new()?;
    let mut owner = deps.owner(h, &authority);
    owner.evidence = &recovery.evidence;
    owner.clock_origin = std::time::Instant::now() - std::time::Duration::from_secs(10);
    let character =
        crate::domain::CharacterId::from_bytes(super::fixture::id(41)).map_err(debug)?;
    let facts = match crate::gameplay_transport::spell_character_facts::load_character_cast_facts(
        &h.root, &authority, character,
    )
    .await
    {
        crate::gameplay_transport::spell_character_facts::CastFactsLoad::Ready {
            facts, ..
        }
        | crate::gameplay_transport::spell_character_facts::CastFactsLoad::NoVocation {
            facts,
            ..
        } => facts,
        _ => return Err("fixture character facts".into()),
    };
    let monk = owner
        .load_monk_state(character)
        .await
        .ok_or("fixture monk state")?;
    {
        let runtime = owner.runtime.lock().await;
        assert!(
            owner
                .states
                .spell_states
                .lock()
                .await
                .initialize(
                    &runtime,
                    deps.actor,
                    deps.admitted.game_session_id,
                    facts,
                    monk,
                    owner.owner_now()
                )
                .is_some()
        );
    }
    owner
        .runtime
        .lock()
        .await
        .initialize_first_entry_position(deps.actor)
        .map_err(debug)?;
    let (current, _) = FreshAdmissionStore::from_root(h.root.clone())
        .current_session_at(deps.admitted.game_session_id)
        .await?;
    let mut admitted = deps.admitted;
    admitted.first_entry = FirstEntryOutcome::Positioned;
    admitted.item_fence = crate::gameplay_transport::item_fence_of(current);
    deps.bind_lease(admitted.item_fence.ok_or("logout session fence")?).await?;
    install_reconnect_conditions(&owner, &deps).await?;
    let before_at = owner.owner_now().get();
    let before = {
        let runtime = owner.runtime.lock().await;
        let mut states = owner.states.spell_states.lock().await;
        let state = states
            .get_mut(&runtime, deps.actor, admitted.game_session_id)
            .ok_or("source state")?;
        let expected = state.owned_conditions().clone();
        let mut next = expected.clone();
        let root = GameplayDecisionRoot::from_bytes([8; 32]);
        let regeneration = ConditionDefinition::new(
            "fixture:c08.regeneration",
            1,
            ConditionValues::SpellRegeneration {
                duration_ms: 60_000,
                sub_id: 0,
                health_gain: 3,
                health_interval_ms: 2_000,
                mana_gain: 2,
                mana_interval_ms: 3_000,
            },
        )
        .ok_or("regeneration definition")?;
        next.apply(
            &regeneration,
            None,
            oteryn_gameplay_foundation::foundation::condition::ConditionSourceKind::SelfUse,
            &[],
            &ApplicationFacts {
                now: before_at,
                base_speed: 220,
                mana_shield_capacity: 0,
                target_reentry_protected: false,
                source_reentry_protected: false,
                target_is_player: true,
                decision_root: &root,
                occurrence: DecisionOccurrenceId::from_bytes([8; 16]),
            },
        )
        .map_err(debug)?;
        // Advance through actual due ticks before saving; a reload must not restart a recipe.
        // Rebase the owner's clock by six seconds, without waiting on wall time.
        let ticks = next.take_due(before_at + 6_000_000, TickFacts::default());
        assert!(!ticks.is_empty());
        state
            .apply_batch_conditions(&expected, &next)
            .map_err(debug)?;
        next
    };
    owner.clock_origin -= std::time::Duration::from_secs(6);
    let logout_before = owner.owner_now().get();
    assert_eq!(
        owner.logout_session(admitted).await,
        crate::gameplay_transport::connection::LogoutReply::Result(
            oteryn_protocol_oteryn::logout::LogoutResult::Accepted
        )
    );
    assert!(
        owner
            .runtime
            .lock()
            .await
            .player_control_facts(deps.actor, admitted.game_session_id)
            .is_err(),
        "logout retires runtime authority"
    );
    let logout_after = owner.owner_now().get();
    drop(owner);
    // A new owner clock and an empty runtime: no same-session or in-memory copy can survive.
    let fresh_deps = Dependencies::new()?;
    let mut fresh_owner = fresh_deps.owner(h, &authority);
    fresh_owner.evidence = &recovery.evidence;
    let token = RecoverySource::fresh_token(91)?;
    let frame = oteryn_protocol_oteryn::encode_client_bootstrap(
        &oteryn_protocol_oteryn::ClientBootstrapValue {
            schema_revision: 1,
            character_id: crate::foundation::CharacterId::decode(
                admitted.item_fence.ok_or("fence")?.character_id.as_bytes(),
            )
            .map_err(debug)?,
            admission_material: token.as_bytes(),
            client_build_id: "c08-conditions",
            supported_capabilities: &[],
        },
    )
    .map_err(debug)?;
    struct FreshIds;
    impl crate::gameplay_transport::connection::ConnectionIdentifiers for FreshIds {
        fn game_session_id(&self) -> Option<crate::foundation::GameSessionId> {
            crate::foundation::GameSessionId::decode(&super::fixture::id(91)).ok()
        }
        fn transport_ref(&self) -> Option<crate::foundation::AuthenticatedTransportRefV1> {
            crate::foundation::AuthenticatedTransportRefV1::decode(&[91; 16]).ok()
        }
    }
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    // Direct admission has no node pump to replenish a holder retired by logout.
    h.root.await_ready().await?;
    let admission_before = fresh_owner.owner_now().get();
    let fresh = crate::gameplay_transport::connection::admit_frame(
        &mut server,
        &frame,
        &fresh_owner,
        &FreshIds,
    )
    .await
    .map_err(|e| format!("C08 fresh admission: {e:?}"))?;
    drop(server);
    let mut output = Vec::new();
    client.read_to_end(&mut output).await?;
    assert_ne!(fresh.game_session_id, admitted.game_session_id);
    assert!(
        matches!(
            fresh.first_entry,
            FirstEntryOutcome::Positioned | FirstEntryOutcome::Reconciled
        ),
        "C08 fresh placement: {:?}",
        fresh.first_entry
    );
    let runtime = fresh_owner.runtime.lock().await;
    let states = fresh_owner.states.spell_states.lock().await;
    let after = states
        .get(
            &runtime,
            fresh.runtime_actor.ok_or("fresh actor")?,
            fresh.game_session_id,
        )
        .ok_or("fresh state")?
        .owned_conditions();
    assert_eq!(
        after.instances().len(),
        3,
        "fresh login must restore poison, haste and regeneration"
    );
    let after_at = fresh_owner.owner_now().get();
    for old in before.instances() {
        let new = after
            .instances()
            .iter()
            .find(|i| i.definition() == old.definition())
            .ok_or("restored definition")?;
        assert_eq!(
            new.remaining_total(),
            old.remaining_total(),
            "remaining DOT damage"
        );
        assert_eq!(new.speed_delta(), old.speed_delta(), "applied speed draw");
        let upper = old
            .remaining_duration_ms(logout_before)
            .ok_or("upper duration")?;
        let lower = old
            .remaining_duration_ms(
                logout_after
                    .saturating_add(after_at - admission_before)
                    .saturating_add(1000),
            )
            .ok_or("lower duration")?;
        let restored = new.remaining_duration_ms(after_at).ok_or("new duration")?;
        if upper >= 0 {
            assert!(
                (lower..=upper).contains(&restored),
                "remaining duration {lower}..={upper} vs {restored}"
            );
        }
    }
    drop(states);
    drop(runtime);
    {
        let mut runtime = fresh_owner.runtime.lock().await;
        let mut states = fresh_owner.states.spell_states.lock().await;
        let actor = fresh.runtime_actor.ok_or("live fresh actor")?;
        let result = states.tick_current_creature_field_damage(
            &mut runtime,
            actor,
            fresh.game_session_id,
            oteryn_simulation_determinism::SemanticTimeMicros::from_micros(after_at + 5_000_000),
            TickFacts::default(),
            None,
        );
        assert!(
            matches!(result, Some(Some(_))),
            "restored ticks must reach the current HP owner"
        );
        let poison = states
            .get(&runtime, actor, fresh.game_session_id)
            .ok_or("ticked player")?
            .owned_conditions()
            .get(
                oteryn_gameplay_domain::domain::condition::ConflictKey::Element(
                    oteryn_gameplay_domain::domain::condition::DotElement::Poison,
                ),
            )
            .ok_or("ticked poison")?;
        assert!(
            poison.remaining_total()
                < before
                    .instances()
                    .iter()
                    .find(|i| i.definition().key() == "fixture:reconnect.poison")
                    .ok_or("old poison")?
                    .remaining_total()
        );
    }
    let fence = fresh.item_fence.ok_or("fresh fence")?;
    // Optional login work can time out before its holder has returned to the pool.
    h.root.await_ready().await?;
    let saved = h
        .root
        .read_character_conditions(&authority, fence.character_id)
        .await
        .map_err(debug)?
        .ok_or("saved conditions")?;
    assert!(saved.lease_generation < fence.character_lease_generation);
    for field in 0..3 {
        let mut stale = fence;
        match field {
            0 => stale.character_lease_generation += 1,
            1 => {
                stale.connection_generation =
                    crate::foundation::ConnectionGeneration::new(2).map_err(debug)?
            }
            _ => {
                stale.scope_ownership_generation =
                    crate::foundation::ScopeOwnershipGeneration::new(2).map_err(debug)?
            }
        }
        let mut candidate = saved.clone();
        candidate.lease_generation = stale.character_lease_generation;
        assert!(
            matches!(
                h.root
                    .save_character_conditions(
                        &authority,
                        &h.node,
                        stale,
                        *fresh.channel_id.as_bytes(),
                        candidate
                    )
                    .await,
                Err(crate::durability::item_use::ItemUseError::AuthorityRejected)
            ),
            "stale condition fence {field}"
        );
    }
    assert_eq!(
        h.root
            .read_character_conditions(&authority, fence.character_id)
            .await
            .map_err(debug)?
            .ok_or("unchanged snapshot")?
            .conditions,
        saved.conditions
    );
    Ok(())
}

#[test]
fn busy_holder_native_house_bootstrap_expires_after_acceptance_postgres() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    super::kill_reward_e2e_fixtures::scenario_thread::run("busy-holder-native-house", move || {
        crate::bestiary_postgres_harness::runtime()?.block_on(async {
            let h = Harness::create_with_admission_seed(admin, "busy_native_house", true, false)
                .await?;
            let result = native_house_deadline(&h).await;
            h.cleanup().await?;
            result
        })
    })
}

async fn native_house_deadline(h: &Harness) -> TestResult {
    use crate::gameplay_transport::connection::{
        AdmissionRefusal, FreshAdmissionAttempt, serve_admitted_by,
    };
    let evidence = RecoverySource::start(h).await?;
    prepare_owned_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let (controller, cells, deps) = prepare_transfer_scene(h).await?;
    let mut owner = deps.owner(h, &authority);
    owner.movement_cells = (&cells).into();
    owner.evidence = &evidence.evidence;
    let source =
        initialize_transfer_source(h, &owner, &deps, cells.scope().generation_digest).await?;
    let (inside, status, _) = drive(&owner, source, false).await?;
    assert_eq!(status, CommandStatus::Accepted);
    owner.active_generation = controller.active();

    // Start the real native House bootstrap at its first mandatory read. Other
    // phases are held constant so an earlier phase cannot decide the result.
    struct Bootstrap<'a, 'r, 'c, 's>(&'a ComposedFreshAdmission<'r, 'c, 's>);
    impl FreshAdmissionAuthority for Bootstrap<'_, '_, '_, '_> {
        async fn admit(
            &self,
            _: FreshAdmissionAttempt<'_>,
        ) -> Result<AdmittedSession, AdmissionRefusal> {
            Err(AdmissionRefusal::Unavailable)
        }
        async fn house_scope_ack(
            &self,
            admitted: AdmittedSession,
        ) -> Result<Option<(u64, Vec<u8>)>, ()> {
            self.0.house_scope_ack(admitted).await
        }
    }
    let held = crate::gameplay_transport::fixture_checkout(h.root.checkout_ready())?;
    let (mut server, mut peer) = tokio::io::duplex(1 << 20);
    let budget = crate::durability::ROOT_RECOVERY_WINDOW;
    let deadline = tokio::time::Instant::now() + budget;
    let end = tokio::time::timeout(
        budget + std::time::Duration::from_secs(1),
        serve_admitted_by(
            &mut server,
            inside,
            &Bootstrap(&owner),
            IDLE_LIVENESS,
            Some(deadline),
        ),
    )
    .await?;
    drop(server);
    assert!(
        matches!(end, ConnectionEnd::AdmittedThenDisconnected(session) if session.game_session_id == inside.game_session_id)
    );
    let frame = crate::gameplay_transport::tcp_tls::read_frame(&mut peer).await?;
    let envelope = decode_wire_envelope(&frame).map_err(debug)?;
    assert_eq!(envelope.message_type(), MessageType::ProtocolError);
    assert_eq!(
        envelope.connection_generation(),
        inside.continuity.connection_generation
    );
    assert_eq!(
        oteryn_protocol_oteryn::decode_protocol_error(envelope.payload())
            .map_err(debug)?
            .error_code,
        1051
    );
    assert!(
        matches!(crate::gameplay_transport::tcp_tls::read_frame(&mut peer).await, Err(error) if error.kind() == std::io::ErrorKind::UnexpectedEof)
    );
    drop(held);
    h.root.await_ready().await?;
    let receipt = h
        .root
        .house_transfer_recovery(inside.game_session_id)
        .await?
        .ok_or("retained House receipt")?;
    assert_eq!(receipt.ack.session, *inside.game_session_id.as_bytes());
    assert_eq!(receipt.source, source.game_session_id);
    assert_eq!(inside.runtime_actor, source.runtime_actor);
    Ok(())
}

#[test]
fn busy_holder_join_preserves_committed_handoff_postgres() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    // The saved-House handoff future needs the stack of `run_saved_house_join_case`.
    super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack("busy-holder-saved-house", 256 << 20, move || {
        crate::bestiary_postgres_harness::runtime()?.block_on(async {
            for after_commit in [false, true] {
                let tag = if after_commit {
                    "saved_house_after_commit"
                } else {
                    "saved_house_before_issue"
                };
                let h =
                    Harness::create_with_admission_seed(admin.clone(), tag, true, false).await?;
                let result = saved_house_join_handoff(&h, if after_commit {
                    SavedHouseJoinCase::AfterCommit
                } else {
                    SavedHouseJoinCase::BeforeIssue
                }).await;
                h.cleanup().await?;
                result?;
            }
            Ok(())
        })
    })
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SavedHouseJoinCase {
    BadgeRetry,
    BeforeIssue,
    AfterCommit,
    OccupiedAfterCommit,
    AccessLostAfterPlacement,
    ReadWaiting,
    ResumeBusy,
    ResumeCollisionBusy,
    RecoveryHolderBusy,
    RecoveryCollisionBusy,
    TempleRelocation,
    Tracker,
    WideSelectionRestore,
    ViewsHolderReplaced,
    OtherContent,
    OtherContentTileGone,
    OtherContentRecovery,
    TileTakenBeforeLogin,
    HouseFullBeforeLogin,
    AccessLostBeforeLogin,
    EntranceTakenBeforeLogin,
    HouseRemovedBeforeLogin,
    HouseHeldByAnotherNodeBeforeLogin,
    HouseFencedBeforeLogin,
}

const BUNDLE_REQUIRED_CAPABILITIES: &[u32] = &[
    oteryn_protocol_oteryn::world_interaction::CAPABILITY_WORLD_INTERACTION_V1,
    oteryn_protocol_oteryn::world_map::CAPABILITY_WORLD_MAP_VIEW_V1,
    oteryn_protocol_oteryn::capability_tables::CAPABILITY_WORLD_SPATIAL_FIELDS,
];

#[test]
fn offline_temple_relocation_admits_saved_house_character_at_channel_temple() -> TestResult {
    run_saved_house_join_case("offline_house_temple", SavedHouseJoinCase::TempleRelocation)
}

#[test]
fn house_join_retires_placed_actor_when_access_is_lost_postgres() -> TestResult {
    run_saved_house_join_case("house_join_access_loss", SavedHouseJoinCase::AccessLostAfterPlacement)
}

#[test]
fn saved_house_recovery_retries_a_refused_holder_checkout_postgres() -> TestResult {
    run_saved_house_join_case("saved_house_recovery_holder", SavedHouseJoinCase::RecoveryHolderBusy)
}

#[test]
fn unpublished_saved_house_recovery_refuses_a_new_resident_at_the_saved_cell_postgres() -> TestResult
{
    run_saved_house_join_case(
        "saved_house_cell_occupied",
        SavedHouseJoinCase::OccupiedAfterCommit,
    )
}

#[test]
fn house_resume_retries_placement_when_the_holder_is_busy_before_prepare_postgres() -> TestResult {
    run_saved_house_join_case(
        "house_resume_placement_busy",
        SavedHouseJoinCase::ResumeBusy,
    )
}

#[path = "house_transfer/collision.rs"]
mod collision;

#[test]
fn committed_house_resume_retries_runtime_contention_postgres() -> TestResult {
    run_saved_house_join_case(
        "house_resume_runtime_busy",
        SavedHouseJoinCase::ResumeCollisionBusy,
    )
}

#[test]
fn live_saved_house_recovery_retries_runtime_contention_postgres() -> TestResult {
    run_saved_house_join_case(
        "house_recovery_runtime_busy",
        SavedHouseJoinCase::RecoveryCollisionBusy,
    )
}

#[test]
fn unpublished_house_collision_read_leaves_runtime_available_while_postgres_waits_postgres()
-> TestResult {
    run_saved_house_join_case(
        "saved_house_collision_read_wait",
        SavedHouseJoinCase::ReadWaiting,
    )
}

#[test]
fn house_join_publishes_selected_cyclopedia_tracker_postgres() -> TestResult {
    run_saved_house_join_case("house_join_tracker", SavedHouseJoinCase::Tracker)
}

#[test]
fn saved_house_badge_retry_runs_on_cadence_without_hireling_postgres() -> TestResult {
    run_saved_house_join_case("saved_house_badge_retry", SavedHouseJoinCase::BadgeRetry)
}

#[test]
fn saved_house_login_repeats_its_view_reads_after_a_replaced_holder_postgres() -> TestResult {
    run_saved_house_join_case("saved_house_views_holder", SavedHouseJoinCase::ViewsHolderReplaced)
}

#[test]
fn capability_handoff_225_saved_house_restore_postgres() -> TestResult {
    run_saved_house_join_case("wide_house_restore", SavedHouseJoinCase::WideSelectionRestore)
}

#[test]
fn saved_house_row_of_other_content_restores_the_house_tile_postgres() -> TestResult {
    run_saved_house_join_case("saved_house_content", SavedHouseJoinCase::OtherContent)
}

#[test]
fn saved_house_row_of_other_content_without_its_tile_takes_the_nearest_house_tile_postgres()
-> TestResult {
    run_saved_house_join_case(
        "saved_house_tile_gone",
        SavedHouseJoinCase::OtherContentTileGone,
    )
}

#[test]
fn saved_house_row_of_other_content_recovers_a_lost_ack_postgres() -> TestResult {
    run_saved_house_join_case(
        "saved_house_content_ack",
        SavedHouseJoinCase::OtherContentRecovery,
    )
}

#[test]
fn saved_house_tile_taken_before_login_enters_the_free_house_tile_beside_it_postgres() -> TestResult
{
    run_saved_house_join_case(
        "saved_house_tile_taken",
        SavedHouseJoinCase::TileTakenBeforeLogin,
    )
}

#[test]
fn saved_house_without_a_free_tile_enters_at_the_house_entrance_postgres() -> TestResult {
    run_saved_house_join_case("saved_house_full", SavedHouseJoinCase::HouseFullBeforeLogin)
}

#[test]
fn saved_house_that_no_longer_admits_the_character_enters_at_the_house_entrance_postgres()
-> TestResult {
    run_saved_house_join_case(
        "saved_house_access_lost",
        SavedHouseJoinCase::AccessLostBeforeLogin,
    )
}

#[test]
fn saved_house_entrance_taken_before_login_enters_the_free_street_tile_near_it_postgres()
-> TestResult {
    run_saved_house_join_case(
        "saved_house_street",
        SavedHouseJoinCase::EntranceTakenBeforeLogin,
    )
}

#[test]
fn saved_house_that_content_no_longer_has_enters_the_entry_start_and_reports_it_postgres()
-> TestResult {
    run_saved_house_join_case(
        "saved_house_removed",
        SavedHouseJoinCase::HouseRemovedBeforeLogin,
    )
}

/// A restarted Node, or the Node a dead one hands the Channel to, does not hold the House scope.
#[test]
fn saved_house_held_by_another_node_enters_at_the_house_entrance_postgres() -> TestResult {
    run_saved_house_join_case(
        "saved_house_other_node",
        SavedHouseJoinCase::HouseHeldByAnotherNodeBeforeLogin,
    )
}

#[test]
fn saved_house_under_a_content_fence_enters_at_the_house_entrance_postgres() -> TestResult {
    run_saved_house_join_case(
        "saved_house_fenced",
        SavedHouseJoinCase::HouseFencedBeforeLogin,
    )
}

/// Mark the saved House row as written by other content. `tile_gone` also puts it on the
/// recorded origin, a Channel tile, as if the House had lost its saved tile.
async fn save_house_row_under_other_content(
    h: &Harness,
    tile_gone: bool,
) -> TestResult<(i32, i32, i16)> {
    let mut tx = h.pool.begin().await?;
    // Only the content changes: the order key stays the one the release wrote.
    sqlx::query("SET LOCAL session_replication_role = replica")
        .execute(&mut *tx)
        .await?;
    let tile = sqlx::query_as(
        "UPDATE game_character_last_positions
         SET coordinate_frame_digest=$2,map_revision_digest=$3,server_artifact_digest=$4,
             tile_x=CASE WHEN $5 THEN origin_tile_x ELSE tile_x END,
             tile_y=CASE WHEN $5 THEN origin_tile_y ELSE tile_y END,
             tile_floor=CASE WHEN $5 THEN origin_tile_floor ELSE tile_floor END
         WHERE character_id=encode($1,'hex')::uuid AND house_key IS NOT NULL
         RETURNING tile_x,tile_y,tile_floor",
    )
    .bind(id(41).as_slice())
    .bind([0xa1_u8; 32].as_slice())
    .bind([0xa2_u8; 32].as_slice())
    .bind([0xa3_u8; 32].as_slice())
    .bind(tile_gone)
    .fetch_one(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(tile)
}

/// The Channel entry start of the cases that must not confuse it with the House entrance.
const STREET_ENTRY_START: (i32, i32, i16) = (32304, 32804, 7);

fn blocks_saved_house_place(case: SavedHouseJoinCase) -> bool {
    matches!(
        case,
        SavedHouseJoinCase::TileTakenBeforeLogin
            | SavedHouseJoinCase::HouseFullBeforeLogin
            | SavedHouseJoinCase::AccessLostBeforeLogin
            | SavedHouseJoinCase::EntranceTakenBeforeLogin
            | SavedHouseJoinCase::HouseRemovedBeforeLogin
            | SavedHouseJoinCase::HouseHeldByAnotherNodeBeforeLogin
            | SavedHouseJoinCase::HouseFencedBeforeLogin
    )
}

/// Something the logged-out Character cannot change keeps it off its saved House place.
async fn block_saved_house_place(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    case: SavedHouseJoinCase,
    left: &oteryn_gameplay_entities::carrier::house_custody::HouseActorState,
) -> TestResult {
    if case == SavedHouseJoinCase::HouseRemovedBeforeLogin {
        let mut tx = h.pool.begin().await?;
        sqlx::query("SET LOCAL session_replication_role=replica")
            .execute(&mut *tx)
            .await?;
        let moved = sqlx::query(
            "UPDATE game_character_last_positions SET house_key='oteryn:content.house.removed' \
             WHERE character_id=encode($1,'hex')::uuid AND house_key IS NOT NULL",
        )
        .bind(id(41).as_slice())
        .execute(&mut *tx)
        .await?;
        assert_eq!(moved.rows_affected(), 1);
        tx.commit().await?;
        return Ok(());
    }
    let closed = match case {
        SavedHouseJoinCase::HouseHeldByAnotherNodeBeforeLogin => Some(
            // The assignment must equal its latest receipt, or no fresh admission is accepted.
            "WITH receipt AS (UPDATE game_runtime_scope_assignment_receipts r \
                 SET holder_node_id=encode($3,'hex')::uuid FROM game_runtime_scope_assignments a \
                 WHERE a.scope_key=game_house_scope_key(encode($1,'hex')::uuid,$2) AND a.state=1 \
                 AND r.scope_key=a.scope_key AND r.source_revision=a.source_revision) \
             UPDATE game_runtime_scope_assignments SET holder_node_id=encode($3,'hex')::uuid \
             WHERE scope_key=game_house_scope_key(encode($1,'hex')::uuid,$2) AND state=1",
        ),
        SavedHouseJoinCase::HouseFencedBeforeLogin => Some(
            "UPDATE game_house_properties SET content_fence_operation=encode($3,'hex')::uuid \
             WHERE world_id=encode($1,'hex')::uuid AND house_key=$2",
        ),
        _ => None,
    };
    if let Some(closed) = closed {
        let mut tx = h.pool.begin().await?;
        sqlx::query("SET LOCAL session_replication_role=replica")
            .execute(&mut *tx)
            .await?;
        let changed = sqlx::query(closed)
            .bind(owner.world_id.as_bytes().as_slice())
            .bind(HOUSE)
            .bind(id(97).as_slice())
            .execute(&mut *tx)
            .await?;
        assert_eq!(changed.rows_affected(), 1);
        tx.commit().await?;
        return Ok(());
    }
    let list = match case {
        SavedHouseJoinCase::AccessLostBeforeLogin
        | SavedHouseJoinCase::EntranceTakenBeforeLogin => Some("guest"),
        // Without its door list a guest may not stand on the threshold either.
        SavedHouseJoinCase::HouseFullBeforeLogin => Some("door:32309:32804:-7"),
        _ => None,
    };
    if let Some(list) = list {
        let mut tx = h.pool.begin().await?;
        sqlx::query("SET LOCAL session_replication_role=replica")
            .execute(&mut *tx)
            .await?;
        let removed = sqlx::query(
            "DELETE FROM game_house_acl_entries WHERE world_id=encode($1,'hex')::uuid \
             AND house_key=$2 AND list_key=$3 AND character_id=encode($4,'hex')::uuid",
        )
        .bind(owner.world_id.as_bytes().as_slice())
        .bind(HOUSE)
        .bind(list)
        .bind(id(41).as_slice())
        .execute(&mut *tx)
        .await?;
        assert_eq!(removed.rows_affected(), 1);
        sqlx::query(
            "UPDATE game_house_properties SET revision=revision+1,acl_revision=acl_revision+1 \
             WHERE world_id=encode($1,'hex')::uuid AND house_key=$2",
        )
        .bind(owner.world_id.as_bytes().as_slice())
        .bind(HOUSE)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
    }
    if case != SavedHouseJoinCase::AccessLostBeforeLogin {
        let entrance = (case == SavedHouseJoinCase::EntranceTakenBeforeLogin)
            .then(|| crate::gameplay_transport::house_query::entrance(HOUSE))
            .flatten();
        let mut resident = left.clone();
        resident.lease = crate::foundation::CharacterLease::new(
            crate::foundation::CharacterId::decode(&id(94)).map_err(debug)?,
            1,
        )
        .map_err(debug)?;
        owner
            .runtime
            .lock()
            .await
            .restore_transfer_actor(
                GameSessionId::decode(&id(95)).map_err(debug)?,
                GameSessionId::decode(&id(94)).map_err(debug)?,
                resident.lease,
                entrance.unwrap_or(resident.position),
                entrance.is_none().then_some(resident),
            )
            .map_err(debug)?;
    }
    Ok(())
}

async fn wide_house_support(owner: &ComposedFreshAdmission<'_, '_, '_>) -> TestResult<Vec<u32>> {
    use crate::gameplay_transport::connection::fresh_capability_selection;
    use oteryn_protocol_oteryn::capability_tables::{BUNDLE_WORLD_OFFERS_V1, GATED};

    let mut supported: Vec<_> = GATED.iter().map(|row| row.0)
        .chain(BUNDLE_WORLD_OFFERS_V1.iter().map(|row| row.0)).collect();
    supported.sort_unstable();
    supported.dedup();
    let selected = fresh_capability_selection(owner, &supported).await.ok_or("House offers")?;
    let mut supported = selected.as_slice().to_vec();
    for index in (0..supported.len()).rev() {
        if supported.len() <= 225 {
            break;
        }
        let id = supported.remove(index);
        if id == wire::CAPABILITY_HOUSE_TRANSFER_V1
            || owner.required_capabilities.authenticate_support(&supported).is_err()
            || fresh_capability_selection(owner, &supported).await
                .is_none_or(|selection| selection.as_slice() != supported)
        {
            supported.insert(index, id);
        }
    }
    assert_eq!(supported.len(), 225, "the saved-House fixture must offer 225 selectable capabilities");
    assert!(supported.contains(&wire::CAPABILITY_HOUSE_TRANSFER_V1));
    Ok(supported)
}

/// PostgreSQL retains a selection as wide as `SELECTED_CAPACITY` and none wider.
async fn assert_retained_selection_bound(pool: &sqlx::PgPool, session: &[u8]) -> TestResult {
    let bound = i32::try_from(crate::gameplay_transport::capabilities::SELECTED_CAPACITY)?;
    let wide = (1..=bound).collect::<Vec<i32>>();
    let over = (1..=bound + 1).collect::<Vec<i32>>();
    const STORE: &str = "UPDATE game_house_transfer_receipts SET selection=$2 \
        WHERE destination_game_session_id=encode($1,'hex')::uuid RETURNING selection";
    const VALID: &str = "SELECT game_activity_selection_valid($1::bigint[])";
    let mut tx = pool.begin().await?;
    // Receipts are immutable for the runtime; only their CHECK constraints are under test here.
    sqlx::query("SET LOCAL session_replication_role = replica").execute(&mut *tx).await?;
    let stored: Vec<i32> =
        sqlx::query_scalar(STORE).bind(session).bind(&wide).fetch_one(&mut *tx).await?;
    assert_eq!(stored, wide);
    assert!(sqlx::query_scalar::<_, bool>(VALID).bind(&wide).fetch_one(&mut *tx).await?);
    assert!(!sqlx::query_scalar::<_, bool>(VALID).bind(&over).fetch_one(&mut *tx).await?);
    let refused = sqlx::query_scalar::<_, Vec<i32>>(STORE)
        .bind(session).bind(&over).fetch_one(&mut *tx).await;
    assert_eq!(
        refused.err().and_then(|error| error.as_database_error()
            .and_then(|error| error.constraint().map(str::to_owned))).as_deref(),
        Some("game_house_transfer_receipts_selection_check"),
    );
    tx.rollback().await?;
    Ok(())
}

fn run_saved_house_join_case(tag: &'static str, case: SavedHouseJoinCase) -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    // Every case polls the same handoff future; its debug-build poll frames exceed 64 MiB
    // once a case serves the admitted connection, so all cases share the large stack.
    super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(tag, 256 << 20, move || {
        crate::bestiary_postgres_harness::runtime()?.block_on(async {
            let h = Harness::create_with_admission_seed(admin, tag, true, false).await?;
            let result = saved_house_join_handoff(&h, case).await;
            h.cleanup().await?;
            result
        })
    })
}

async fn relocate_saved_house(
    h: &Harness,
    deps: &Dependencies,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    seal: &crate::character_recovery_fence::SealedCharacterRecoveryFence<'_>,
    supported_capabilities: &[u32],
) -> TestResult {
    use crate::durability::admission_authority_guards::{
        AdmissionGuardStore, GuardPublicationDisposition,
    };
    use crate::durability::runtime_scope_assignment::{
        AssignmentCommand, AssignmentOutcome, AssignmentRequest, ControlActor, OperationKey,
        RuntimeScopeAssignmentWriter,
    };
    use crate::foundation::admission_authority_publication::{
        AdmissionAuthorityGuardKeyV1, AdmissionAuthorityGuardStateV1,
        AdmissionAuthorityPublicationV1, AdmissionPublicationPreconditionV1,
    };

    let temple = owner.runtime.lock().await.respawn_position();
    let world = crate::gameplay_transport::canonical_uuid(owner.world_id.as_bytes());
    let channel = crate::gameplay_transport::canonical_uuid(owner.channel_id.as_bytes());
    let character = crate::gameplay_transport::canonical_uuid(&id(41));
    let operation = crate::gameplay_transport::canonical_uuid(&id(94));
    let deployment = format!("test:{}", crate::gameplay_transport::canonical_uuid(&id(96)));
    let label: String = sqlx::query_scalar(
        "SELECT format('ALTER DATABASE %I SET oteryn.offline_deployment = %L', current_database(), $1::text)",
    )
    .bind(&deployment)
    .fetch_one(&h.pool)
    .await?;
    sqlx::query(sqlx::AssertSqlSafe(label)).execute(&h.pool).await?;
    let recovery = seal.record().recovery_event_id;
    let bundle = [6_u8; 32];
    let public_temple = serde_json::json!({"1": [temple.x, temple.y, temple.floor]});
    sqlx::query(
        "INSERT INTO game_content_activation_temples
         SELECT world_id,$2::text::uuid,1,map_revision_digest,coordinate_frame_digest,$3,1,$4
         FROM game_character_last_positions WHERE character_id=$1::text::uuid",
    )
    .bind(&character)
    .bind(&channel)
    .bind(bundle.as_slice())
    .bind(public_temple)
    .execute(&h.pool)
    .await?;
    let read_saved = || async {
        sqlx::query_as::<_, (serde_json::Value, String, Option<String>)>(
            "SELECT to_jsonb(p)-ARRAY['tile_x','tile_y','tile_floor','write_sequence',
                        'house_key','origin_channel_id','origin_tile_x','origin_tile_y','origin_tile_floor'],
                    write_sequence::text,house_key
             FROM game_character_last_positions p WHERE character_id=$1::text::uuid",
        )
        .bind(&character)
        .fetch_one(&h.pool)
        .await
    };
    let (before, sequence, house) = read_saved().await?;
    assert_eq!(
        house.as_deref(),
        Some(HOUSE),
        "terminal release saved a House position"
    );
    let revision: String = sqlx::query_scalar(
        "SELECT character_revision::text FROM game_character_roots WHERE character_id=$1::text::uuid",
    )
    .bind(&character)
    .fetch_one(&h.pool)
    .await?;
    h.root
        .revoke_node_registration(h.node.fact())
        .await
        .map_err(debug)?;
    let mut offline = h.pool.begin().await?;
    sqlx::query("SET LOCAL transaction_timeout = '1s'")
        .execute(&mut *offline)
        .await?;
    sqlx::query(
        "INSERT INTO game_admin_offline_executor_actors
         SELECT oid, $1, rolname FROM pg_roles WHERE rolname=session_user",
    )
    .bind(&deployment)
    .execute(&mut *offline)
    .await?;
    sqlx::query("SELECT public.game_admin_offline_lock_executor_slot()")
        .execute(&mut *offline)
        .await?;
    let placed: (i32, i32, i16) = sqlx::query_as(
        "SELECT x,y,floor FROM game_character_last_positions p,
         LATERAL game_admin_offline_relocate(
           $1::text::uuid,$2::text::uuid,$3::text::uuid,$4::text::numeric,
           p.character_lease_generation,$5::text::numeric,$6,encode($7,'hex')::uuid,1,
           convert_to(jsonb_build_object(
             'version',1,'operation_id',$8::text,'world_id',$1::text,
             'operator',session_user,'reason','offline temple regression','deployment',$9::text,
             'action',jsonb_build_object('action','relocate','request',jsonb_build_object(
               'channel',$2::text,'character',$3::text,'character_revision',$4::text,
               'lease_generation',p.character_lease_generation,'write_sequence',$5::text,
               'bundle_digest',encode($6,'hex'),'recovery_event',encode($7,'hex'),
               'node_config','fixture.toml')))::text,'UTF8'))
         WHERE p.character_id=$3::text::uuid",
    )
    .bind(&world)
    .bind(&channel)
    .bind(&character)
    .bind(revision)
    .bind(&sequence)
    .bind(bundle.as_slice())
    .bind(recovery.as_slice())
    .bind(operation)
    .bind(deployment)
    .fetch_one(&mut *offline)
    .await?;
    offline.commit().await?;
    assert_eq!(placed, (temple.x, temple.y, temple.floor));
    let (after, relocated_sequence, house) = read_saved().await?;
    assert_eq!(
        before, after,
        "relocation preserves the saved position provenance, vitals and rest"
    );
    assert_eq!(
        relocated_sequence.parse::<u64>()?,
        sequence.parse::<u64>()? + 1
    );
    // The last-position constraint requires the four origin fields to be null
    // whenever house_key is null.
    let cleared_house_scope = house.is_none();

    let node = crate::bestiary_postgres_harness::register(&h.root, 2).await?;
    h.root.claim_native_admission_source_custody(&node).await?;
    let scope = crate::bestiary_postgres_harness::scope()?;
    sqlx::query(
        "INSERT INTO game_control_scope_grants
         VALUES(session_user,$1::text::uuid,$2::text::uuid,2)",
    )
    .bind(&world)
    .bind(&channel)
    .execute(&h.pool)
    .await?;
    let predecessor = h
        .root
        .read_runtime_scope_predecessor(scope)
        .await
        .map_err(debug)?
        .ok_or("Channel assignment before restart")?;
    let writer = RuntimeScopeAssignmentWriter::open(h.root.clone(), "sequencer-writer")
        .await
        .map_err(debug)?;
    let outcome = writer
        .submit(&AssignmentRequest {
            operation_key: OperationKey::from_bytes([95; 32]),
            actor: ControlActor::new("oteryn_test_admin").map_err(debug)?,
            command: AssignmentCommand::Replace {
                scope,
                predecessor,
                target: node.fact(),
            },
        })
        .await
        .map_err(debug)?;
    let AssignmentOutcome::Committed(receipt) = outcome else {
        return Err(format!("could not restart the Channel: {outcome:?}").into());
    };
    let generation = receipt.assignment.ownership_generation;
    let key = AdmissionAuthorityGuardKeyV1::Runtime(scope);
    let previous = AdmissionGuardStore::from_root(h.root.clone())
        .load(std::slice::from_ref(&key))
        .await?
        .pop()
        .flatten()
        .ok_or("fenced Runtime readiness")?;
    let now = sqlx::query_scalar("SELECT floor(extract(epoch FROM clock_timestamp()))::bigint")
        .fetch_one(&h.pool)
        .await?;
    let mut publisher = super::fresh_fixture::fresh::Source::new(now)?;
    publisher.rows.retain(|row| row.key == key);
    let row = publisher
        .rows
        .first_mut()
        .ok_or("fixture Runtime readiness")?;
    let AdmissionAuthorityGuardStateV1::Runtime {
        ownership_generation,
        ..
    } = &mut row.state
    else {
        return Err("fixture Runtime readiness shape".into());
    };
    *ownership_generation = generation;
    row.precondition = AdmissionPublicationPreconditionV1::CompareAndSet {
        expected_publication_revision: previous.publication_revision,
    };
    row.publication_revision = previous.publication_revision + 1;
    row.source.source_revision = previous.source.source_revision + 1;
    row.source.decision_identity = format!("offline-house-temple-ready-{generation}");
    let publication = AdmissionAuthorityPublicationV1::prepare(&publisher, now).map_err(debug)?;
    assert_eq!(
        h.root
            .publish_runtime_readiness(&node, &publication)
            .await
            .map_err(debug)?,
        GuardPublicationDisposition::Applied
    );
    {
        let mut runtime = owner.runtime.lock().await;
        *runtime = ChannelRuntimeV1::from_committed_assignment(
            owner.world_id,
            owner.channel_id,
            node.fact().node_id(),
            node.fact().registration_revision(),
            generation,
            receipt.assignment.source_revision,
            &receipt.assignment.decision_identity,
            2,
            runtime.content_pin().clone(),
        )
        .map_err(debug)?;
    }
    let scope_generation =
        crate::foundation::ScopeOwnershipGeneration::new(generation).map_err(debug)?;
    let door_content =
        crate::world_runtime::ReferenceContentGeneration::from_content(deps.room.door())
            .map_err(debug)?;
    let door_fence = crate::world_runtime::ScopeContentGenerationFence::for_test(
        scope,
        scope_generation,
        door_content,
    );
    *deps.door.lock().await = crate::world_runtime::bind_native_entry_door(
        deps.room.door(),
        &door_fence,
        scope,
        scope_generation,
    )
    .map_err(debug)?;
    let mut restarted = deps.owner_from(&h.root, &node, owner.character);
    restarted.movement_cells = owner.movement_cells.clone();
    restarted.active_generation = owner.active_generation;
    restarted.evidence = owner.evidence;
    restarted.required_capabilities =
        crate::gameplay_transport::world_required_capabilities::BoundRequiredCapabilities::for_channel_boot(
            BUNDLE_REQUIRED_CAPABILITIES, scope, generation, "policy-1", restarted.offered_capabilities(),
        ).map_err(debug)?;
    let mut supported = restarted.required_capabilities.effective().to_vec();
    supported.extend_from_slice(supported_capabilities);
    supported.sort_unstable();
    supported.dedup();
    let token = RecoverySource::fresh_token_for_generation(93, id(40), id(41), generation)?;
    let frame = oteryn_protocol_oteryn::encode_client_bootstrap(
        &oteryn_protocol_oteryn::ClientBootstrapValue {
            schema_revision: 1,
            character_id: crate::foundation::CharacterId::decode(&id(41)).map_err(debug)?,
            admission_material: token.as_bytes(),
            client_build_id: "offline-house-temple",
            supported_capabilities: &supported,
        },
    )
    .map_err(debug)?;
    let (mut server, _client) = tokio::io::duplex(1 << 20);
    let admitted = crate::gameplay_transport::connection::admit_frame(
        &mut server,
        &frame,
        &restarted,
        &crate::gameplay_transport::SecureIdentifiers,
    )
    .await
    .map_err(debug)?;
    assert_eq!(admitted.first_entry, FirstEntryOutcome::Positioned);
    let actor = admitted.runtime_actor.ok_or("relocated actor")?;
    assert_eq!(actor.runtime_scope(), scope);
    let position = owner
        .runtime
        .lock()
        .await
        .read_actor_position(actor)
        .map_err(debug)?;
    assert_eq!(position.position(), temple);
    assert!(
        cleared_house_scope,
        "relocation retained saved House metadata"
    );
    eprintln!("OFFLINE_HOUSE_TEMPLE POSTGRES_CASE_COMPLETED");
    Ok(())
}

async fn saved_house_join_handoff(h: &Harness, case: SavedHouseJoinCase) -> TestResult {
    let after_commit = case != SavedHouseJoinCase::BeforeIssue;
    use crate::gameplay_transport::TerminalRelease;
    use crate::gameplay_transport::connection::join_recovery::{
        HouseJoinStage, JOIN_RECOVERY, JoinRecovery,
    };
    use crate::gameplay_transport::connection::{
        ConnectionIdentifiers, GraceExpiryResult, admit_frame_by,
    };
    use crate::gameplay_transport::house_transfer::{
        SAVED_HOUSE_JOIN_BARRIER, SavedHouseJoinBarrier, SavedHouseJoinPause,
    };
    use crate::gameplay_transport::world_spatial::{StepDirection, StepDisposition};
    use std::{
        sync::Arc,
        time::{Duration, Instant},
    };
    use tokio::sync::Notify;

    let evidence = RecoverySource::start(h).await?;
    prepare_owned_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let (content, cells, deps) = if blocks_saved_house_place(case) {
        super::house_transfer_fixtures::prepare_transfer_scene_starting_at(h, STREET_ENTRY_START)
            .await?
    } else {
        prepare_transfer_scene(h).await?
    };
    let mut owner = deps.owner(h, &authority);
    owner.movement_cells = (&cells).into();
    owner.evidence = &evidence.evidence;
    let guest = matches!(
        case,
        SavedHouseJoinCase::AccessLostAfterPlacement
            | SavedHouseJoinCase::HouseFullBeforeLogin
            | SavedHouseJoinCase::AccessLostBeforeLogin
            | SavedHouseJoinCase::EntranceTakenBeforeLogin
    );
    let mut source = if guest {
        use super::house_transfer_fixtures::{
            create_other_house_owner, initialize_transfer_source_for_owner,
        };
        let landlord = create_other_house_owner(h, &authority, &evidence.evidence).await?;
        let source = initialize_transfer_source_for_owner(
            h, &owner, &deps, cells.scope().generation_digest, landlord,
        ).await?;
        let mut tx = h.pool.begin().await?;
        sqlx::query("SET LOCAL session_replication_role=replica").execute(&mut *tx).await?;
        // The entrance is an exact door: a guest also needs its door list.
        sqlx::query("INSERT INTO game_house_acl_entries(world_id,house_key,list_key,character_id) SELECT encode($1,'hex')::uuid,$2,list,encode($3,'hex')::uuid FROM unnest(ARRAY['guest','door:32309:32804:-7']) AS list")
            .bind(source.world_id.as_bytes().as_slice()).bind(HOUSE).bind(id(41).as_slice())
            .execute(&mut *tx).await?;
        tx.commit().await?;
        source
    } else {
        initialize_transfer_source(h, &owner, &deps, cells.scope().generation_digest).await?
    };
    if case == SavedHouseJoinCase::BadgeRetry {
        source.continuity.selected_capabilities =
            crate::gameplay_transport::connection::fresh_capability_selection(
                &owner, &[wire::CAPABILITY_HOUSE_TRANSFER_V1],
            )
            .await
            .ok_or("House transfer selection")?;
    }
    if case == SavedHouseJoinCase::Tracker {
        use oteryn_protocol_oteryn::cyclopedia_tracker::CAPABILITY_CYCLOPEDIA_TRACKER_V1;
        owner.active_generation = content.active();
        owner.required_capabilities =
            crate::gameplay_transport::world_required_capabilities::BoundRequiredCapabilities::for_channel_boot(
                BUNDLE_REQUIRED_CAPABILITIES,
                crate::foundation::RuntimeScopeRefV1::channel(source.world_id, source.channel_id),
                source.item_fence.ok_or("source fence")?.scope_ownership_generation.get(),
                "policy-1",
                owner.offered_capabilities(),
            ).map_err(debug)?;
        let mut supported = owner.required_capabilities.effective().to_vec();
        supported.extend([wire::CAPABILITY_HOUSE_TRANSFER_V1, CAPABILITY_CYCLOPEDIA_TRACKER_V1]);
        source.continuity.selected_capabilities =
            crate::gameplay_transport::connection::fresh_capability_selection(&owner, &supported)
                .await.ok_or("selection")?;
        assert!(source.continuity.selected_capabilities.contains(CAPABILITY_CYCLOPEDIA_TRACKER_V1));
    }
    let (inside, status, _) = drive(&owner, source, false).await?;
    assert_eq!(status, CommandStatus::Accepted);
    if case == SavedHouseJoinCase::Tracker {
        return Ok(());
    }
    owner.active_generation = content.active();
    // The entry handoff stands on the closed threshold. Save a walkable
    // interior position that the fresh-admission placement guard can restore.
    let step = owner.house_paced_step(
        inside.runtime_actor.ok_or("House actor")?,
        inside.game_session_id,
        StepDirection::East,
    );
    let (step, _) = if case == SavedHouseJoinCase::ReadWaiting {
        super::house_transfer_fixtures::with_contended_house_step(h, &owner, HOUSE, step)
            .await?
    } else {
        step.await
    };
    assert_eq!(step.disposition, StepDisposition::Moved);
    if matches!(
        case,
        SavedHouseJoinCase::ResumeBusy | SavedHouseJoinCase::ResumeCollisionBusy
    ) {
        owner.note_house_input(inside).await?;
        assert!(
            h.root
                .house_transfer_recovery(inside.game_session_id)
                .await?
                .ok_or("House transfer")?
                .started
        );
        assert_eq!(
            owner
                .lose_control_for_cause(inside, Duration::ZERO, None)
                .await,
            crate::gameplay_transport::connection::ControlLossResult::Recorded
        );
        let token = RecoverySource::token(7)?;
        let check_runtime = case == SavedHouseJoinCase::ResumeCollisionBusy;
        let collision_busy = Arc::new(Notify::new());
        let barrier = Arc::new(crate::gameplay_transport::resume::PrepareTestBarrier {
            pause_before_house_placement: !check_runtime,
            pause_after_house_commit: check_runtime,
            ..Default::default()
        });
        let mut resume = std::pin::pin!(
            crate::gameplay_transport::house_transfer::HOUSE_RESUME_COLLISION_BUSY.scope(
                Arc::clone(&collision_busy),
                crate::gameplay_transport::resume::PREPARE_TEST_BARRIER.scope(
                    Arc::clone(&barrier),
                    resume_same_session(
                        &owner,
                        inside.game_session_id,
                        &token,
                        10,
                        inside.continuity.selected_capabilities.as_slice(),
                    )
                )
            )
        );
        if check_runtime {
            wait_for_resume_barrier(resume.as_mut(), &barrier.committed).await?;
            barrier.readback_release.notify_one();
            // The read first borrows the runtime to take its snapshot. Hold it
            // only after the detached SQL has begun, so the installation races.
            collision::contend_resume_collision_runtime(
                h,
                &owner,
                HOUSE,
                &collision_busy,
                resume.as_mut(),
            )
            .await?;
            let resumed = resume.await?;
            assert_eq!(resumed.runtime_actor, inside.runtime_actor);
            assert_eq!(resumed.game_session_id, inside.game_session_id);
            assert_eq!(
                resumed.continuity.connection_generation,
                inside.continuity.connection_generation + 1
            );
            return Ok(());
        }
        wait_for_resume_barrier(resume.as_mut(), &barrier.ready).await?;
        let mut held = crate::gameplay_transport::fixture_checkout(h.root.checkout_ready())?;
        barrier.release.notify_one();
        let pending = std::future::poll_fn(|cx| {
            std::task::Poll::Ready(std::future::Future::poll(resume.as_mut(), cx).is_pending())
        })
        .await;
        assert!(
            pending,
            "a busy placement read must keep the resume pending"
        );
        assert_eq!(
            held.return_to_pool_observed_until(
                Instant::now() + crate::durability::DB_PASS_DEADLINE
            )
            .await,
            sqlx::pool::PoolConnectionReturnDisposition::ReturnedToIdle,
        );
        let resumed = resume.await?;
        assert_eq!(resumed.runtime_actor, inside.runtime_actor);
        assert_eq!(resumed.game_session_id, inside.game_session_id);
        let mut blocker = h.pool.begin().await?;
        let pid: i32 = sqlx::query_scalar("SELECT pg_backend_pid()").fetch_one(&mut *blocker).await?;
        sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended('oteryn:house-items:'||encode($1,'hex')::uuid::text||':'||$2,0))")
            .bind(resumed.world_id.as_bytes().as_slice()).bind(HOUSE)
            .execute(&mut *blocker).await?;
        let mut read = std::pin::pin!(owner.read_house_resume(
            resumed.runtime_actor.ok_or("House actor")?, resumed.game_session_id,
        ));
        let waiting = async {
            loop {
                let blocked: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM pg_locks WHERE NOT granted AND $1=ANY(pg_blocking_pids(pid)))")
                    .bind(pid).fetch_one(&h.pool).await?;
                if blocked {
                    return Ok::<_, sqlx::Error>(());
                }
                tokio::task::yield_now().await;
            }
        };
        tokio::select! {
            result = read.as_mut() => return Err(format!("House resume read ended before the collision wait: {result:?}").into()),
            result = tokio::time::timeout(crate::durability::DB_PASS_DEADLINE, waiting) => result??,
        }
        assert!(owner.runtime.try_lock().is_ok(), "House resume may not hold runtime while waiting for SQL");
        blocker.rollback().await?;
        assert!(read.await?);

        return Ok(());
    }
    // A changed place in a House is stored by the look itself, not by the next periodic pass.
    let resident = inside.runtime_actor.ok_or("House actor")?;
    let positions = &owner.states.last_positions;
    positions.unsettled(inside.game_session_id, resident);
    let journal = {
        let runtime = owner.runtime.lock().await;
        let binding = runtime.binding();
        crate::gameplay_transport::channel_journal::ChannelJournal::new(
            true,
            binding.runtime_scope(),
            binding.scope_generation(),
            None,
            Default::default(),
        )
    };
    owner.record_positions(&journal).await;
    assert!(
        positions
            .tracked(inside.game_session_id)
            .is_some_and(|track| !track.unsure),
        "the House writer answered"
    );
    assert_eq!(owner.write_due_last_positions(true).await, 0);
    let controller = inside.controller.ok_or("House controller")?;
    let left = owner
        .runtime
        .lock()
        .await
        .house_actor_state(
            inside.runtime_actor.ok_or("House actor")?,
            inside.game_session_id,
        )
        .map_err(debug)?;
    assert_eq!(
        tokio::time::timeout(
            Duration::from_secs(10),
            owner.release_terminal(inside, TerminalRelease::StaffKick(controller.transport),)
        )
        .await?,
        GraceExpiryResult::Released,
    );
    if case == SavedHouseJoinCase::TempleRelocation {
        return Box::pin(relocate_saved_house(
            h,
            &deps,
            &owner,
            &seal,
            inside.continuity.selected_capabilities.as_slice(),
        ))
        .await;
    }
    let other_content = match case {
        SavedHouseJoinCase::OtherContent
        | SavedHouseJoinCase::OtherContentTileGone
        | SavedHouseJoinCase::OtherContentRecovery => Some(
            save_house_row_under_other_content(h, case == SavedHouseJoinCase::OtherContentTileGone)
                .await?,
        ),
        _ => None,
    };
    let blocked_before_login = blocks_saved_house_place(case);
    if blocked_before_login {
        block_saved_house_place(h, &owner, case, &left).await?;
    }
    let token = RecoverySource::fresh_token(93)?;
    let source_session = GameSessionId::decode(&id(93)).map_err(debug)?;
    struct Candidate(GameSessionId);
    impl ConnectionIdentifiers for Candidate {
        fn game_session_id(&self) -> Option<GameSessionId> {
            Some(self.0)
        }
        fn transport_ref(&self) -> Option<crate::foundation::AuthenticatedTransportRefV1> {
            crate::foundation::AuthenticatedTransportRefV1::decode(&[93; 16]).ok()
        }
    }
    let wide_restore = case == SavedHouseJoinCase::WideSelectionRestore;
    let supported = if wide_restore {
        owner.store = Some(super::store_fixtures::platform(source.world_id.as_bytes()));
        wide_house_support(&owner).await?
    } else {
        inside.continuity.selected_capabilities.as_slice().to_vec()
    };
    let frame = oteryn_protocol_oteryn::encode_client_bootstrap(
        &oteryn_protocol_oteryn::ClientBootstrapValue {
            schema_revision: 1,
            character_id: crate::foundation::CharacterId::decode(&id(41)).map_err(debug)?,
            admission_material: token.as_bytes(),
            client_build_id: "busy-holder-saved-house",
            supported_capabilities: &supported,
        },
    )
    .map_err(debug)?;
    if wide_restore {
        let (mut server, _client) = tokio::io::duplex(1 << 20);
        let admitted = Box::pin(admit_frame_by(
            &mut server, &frame, &owner, &Candidate(source_session),
            tokio::time::Instant::now() + crate::durability::ROOT_RECOVERY_WINDOW,
        )).await.map_err(|end| format!("saved House restore with 225 capabilities: {end:?}"))?;
        assert_eq!(admitted.continuity.selected_capabilities.as_slice(), supported);
        let receipt = h.root.house_transfer_recovery(admitted.game_session_id)
            .await?.ok_or("saved House receipt")?;
        assert!(receipt.admission_restore);
        assert_eq!(receipt.ack.selection, supported);
        let persisted: Vec<i32> = sqlx::query_scalar(
            "SELECT selection FROM game_house_transfer_receipts WHERE destination_game_session_id=encode($1,'hex')::uuid",
        )
        .bind(admitted.game_session_id.as_bytes().as_slice())
        .fetch_one(&h.pool)
        .await?;
        assert!(persisted.iter().copied().map(i64::from).eq(supported.iter().copied().map(i64::from)));
        assert_retained_selection_bound(&h.pool, admitted.game_session_id.as_bytes().as_slice()).await?;
        eprintln!("CAPABILITY_HANDOFF POSTGRES_CASE_COMPLETED saved_house_restore selected={}", persisted.len());
        return Ok(());
    }
    if case == SavedHouseJoinCase::ViewsHolderReplaced {
        // The handoff is committed and placed; the holder goes before the views are read.
        let barrier = Arc::new(SavedHouseJoinBarrier {
            stage: SavedHouseJoinPause::BeforeViews,
            reached: Notify::new(),
            release: Notify::new(),
        });
        let (mut server, _client) = tokio::io::duplex(1 << 20);
        let candidate = Candidate(source_session);
        let admit = SAVED_HOUSE_JOIN_BARRIER.scope(
            Arc::clone(&barrier),
            admit_frame_by(
                &mut server,
                &frame,
                &owner,
                &candidate,
                tokio::time::Instant::now() + crate::durability::ROOT_RECOVERY_WINDOW,
            ),
        );
        let replace = async {
            barrier.reached.notified().await;
            h.root.await_ready().await.map_err(debug)?;
            crate::gameplay_transport::fixture_checkout(h.root.checkout_ready())
                .map_err(debug)?
                .close()
                .await
                .map_err(debug)?;
            assert!(!h.root.is_ready());
            barrier.release.notify_one();
            Ok::<_, Box<dyn std::error::Error>>(())
        };
        let (admitted, replaced) = Box::pin(async { tokio::join!(admit, replace) }).await;
        replaced?;
        let admitted =
            admitted.map_err(|end| format!("a replaced holder refused the House login: {end:?}"))?;
        let fence = admitted.item_fence.ok_or("saved House fence")?;
        assert!(matches!(
            fence.runtime_scope,
            crate::foundation::RuntimeScopeRefV1::Instance { .. }
        ));
        return Ok(());
    }
    if let Some((x, y, floor)) = other_content
        && case != SavedHouseJoinCase::OtherContentRecovery
    {
        let (mut server, _client) = tokio::io::duplex(1 << 20);
        let admitted = Box::pin(admit_frame_by(
            &mut server,
            &frame,
            &owner,
            &Candidate(source_session),
            tokio::time::Instant::now() + crate::durability::ROOT_RECOVERY_WINDOW,
        ))
        .await
        .map_err(|end| format!("login with a House row of other content: {end:?}"))?;
        assert_eq!(admitted.first_entry, FirstEntryOutcome::Positioned);
        let actor = admitted.runtime_actor.ok_or("restored actor")?;
        let scope = admitted.item_fence.ok_or("restored fence")?.runtime_scope;
        let (x, y, floor) = if case == SavedHouseJoinCase::OtherContentTileGone {
            // The row stands on the street tile; the House tile north of it is the nearest.
            assert_eq!((x, y, floor), (32309, 32805, 7));
            (32309, 32804, 7)
        } else {
            (x, y, floor)
        };
        assert!(matches!(
            scope,
            crate::foundation::RuntimeScopeRefV1::Instance { .. }
        ));
        h.root.await_ready().await?;
        let healed = h
            .root
            .house_transfer_recovery(admitted.game_session_id)
            .await?
            .ok_or("saved House receipt")?
            .placement
            .record;
        let runtime = owner.runtime.lock().await;
        assert_eq!(
            runtime
                .house_actor_state(actor, admitted.game_session_id)
                .map_err(debug)?
                .position,
            crate::foundation::LocalPosition { x, y, floor },
        );
        assert_eq!(
            (healed.cell.x, healed.cell.y, healed.cell.floor),
            (x, y, floor)
        );
        let pin = runtime.content_pin();
        assert_eq!(healed.coordinate_frame_digest, pin.frame_binding_digest());
        assert_eq!(healed.map_revision_digest, runtime.map_revision_digest());
        assert_eq!(healed.server_artifact_digest, pin.server_artifact_digest());
        eprintln!("SAVED_HOUSE_OTHER_CONTENT POSTGRES_CASE_COMPLETED");
        return Ok(());
    }
    if blocked_before_login {
        let (mut server, _client) = tokio::io::duplex(1 << 20);
        let candidate = Candidate(source_session);
        let mut login = Box::pin(admit_frame_by(
            &mut server,
            &frame,
            &owner,
            &candidate,
            tokio::time::Instant::now() + crate::durability::ROOT_RECOVERY_WINDOW,
        ));
        let mut lines = Vec::new();
        let admitted = std::future::poll_fn(|cx| {
            let mut polled = std::task::Poll::Pending;
            lines.extend(oteryn_error_codes::capture(|| {
                polled = login.as_mut().poll(cx);
            }));
            polled
        })
        .await
        .map_err(|end| format!("login while the saved House place is blocked: {end:?} {lines:?}"))?;
        drop(login);
        assert_eq!(
            lines
                .iter()
                .filter(|line| line.contains("event=house_entrance_unavailable"))
                .count(),
            usize::from(case == SavedHouseJoinCase::HouseRemovedBeforeLogin),
            "{lines:?}"
        );
        assert_eq!(admitted.first_entry, FirstEntryOutcome::Positioned);
        let actor = admitted.runtime_actor.ok_or("admitted actor")?;
        let scope = admitted.item_fence.ok_or("admitted fence")?.runtime_scope;
        // The last login read may still be handing its connection back.
        h.root.await_ready().await?;
        let receipt = h
            .root
            .house_transfer_recovery(admitted.game_session_id)
            .await?;
        if case == SavedHouseJoinCase::TileTakenBeforeLogin {
            // The threshold is the only other tile of this House and its owner may stand on it.
            assert_eq!(scope, left.scope);
            let receipt = receipt.ok_or("saved House receipt")?;
            assert!(receipt.admission_restore);
            let placed = receipt.placement.record.cell;
            assert_eq!((placed.x, placed.y, placed.floor), (32309, 32804, 7));
            assert_eq!(
                owner
                    .runtime
                    .lock()
                    .await
                    .house_actor_state(actor, admitted.game_session_id)
                    .map_err(debug)?
                    .position,
                crate::foundation::LocalPosition {
                    x: placed.x,
                    y: placed.y,
                    floor: placed.floor,
                },
            );
            let transfers: i64 = sqlx::query_scalar(
                "SELECT count(*) FROM game_house_transfer_receipts \
                 WHERE source_game_session_id=encode($1,'hex')::uuid",
            )
            .bind(source_session.as_bytes().as_slice())
            .fetch_one(&h.pool)
            .await?;
            assert_eq!(transfers, 1, "a probed tile commits nothing");
        } else {
            assert_eq!(admitted.game_session_id, source_session);
            assert!(matches!(
                scope,
                crate::foundation::RuntimeScopeRefV1::Channel { .. }
            ));
            assert!(receipt.is_none(), "no House handoff may commit");
            let entrance =
                crate::gameplay_transport::house_query::entrance(HOUSE).ok_or("House entrance")?;
            let expected = match case {
                // The only free street tile within 3 of the entrance.
                SavedHouseJoinCase::EntranceTakenBeforeLogin => (32306, 32804, 7),
                SavedHouseJoinCase::HouseRemovedBeforeLogin => STREET_ENTRY_START,
                _ => (entrance.x, entrance.y, entrance.floor),
            };
            let runtime = owner.runtime.lock().await;
            let placed = runtime
                .read_actor_position(actor)
                .map_err(debug)?
                .position();
            assert_eq!((placed.x, placed.y, placed.floor), expected);
        }
        eprintln!("SAVED_HOUSE_PLACE_BLOCKED POSTGRES_CASE_COMPLETED");
        return Ok(());
    }
    if case == SavedHouseJoinCase::BadgeRetry {
        sqlx::query("INSERT INTO game_account_loyalty_projections(account_id,loyalty_points,platform_revision) SELECT account_id,101,1 FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid")
            .bind(id(41).as_slice()).execute(&h.pool).await?;
        let mut badges_locked = h.pool.begin().await?;
        sqlx::query("LOCK TABLE game_account_badges IN ACCESS EXCLUSIVE MODE")
            .execute(&mut *badges_locked).await?;
        let (mut server, mut client) = tokio::io::duplex(1 << 20);
        let limit = crate::durability::ROOT_RECOVERY_WINDOW;
        let admitted = admit_frame_by(
            &mut server, &frame, &owner, &Candidate(source_session),
            tokio::time::Instant::now() + limit,
        ).await.map_err(debug)?;
        let fence = admitted.item_fence.ok_or("saved House fence")?;
        assert!(matches!(fence.runtime_scope, crate::foundation::RuntimeScopeRefV1::Instance { .. }));
        assert!(owner.states.title_refresh.is_marked(fence.character_id));
        badges_locked.rollback().await?;
        let granted = || async {
            sqlx::query_scalar::<_, bool>("SELECT EXISTS(SELECT 1 FROM game_account_badges b JOIN game_character_roots r USING(account_id) WHERE r.character_id=encode($1,'hex')::uuid AND b.badge=$2)")
                .bind(fence.character_id.as_bytes().as_slice())
                .bind(i16::from(oteryn_protocol_oteryn::cyclopedia_character::Badge::TibiaLoyalistGrade1.id()))
                .fetch_one(&h.pool).await
        };
        assert!(!granted().await?);
        let watch = async {
            loop {
                let frame = crate::gameplay_transport::tcp_tls::read_frame(&mut client).await?;
                if decode_wire_envelope(&frame)?.message_type() == MessageType::SnapshotCommit {
                    break;
                }
            }
            while !granted().await? {
                tokio::time::sleep(Duration::from_millis(25)).await;
            }
            client.shutdown().await?;
            Ok::<_, Box<dyn std::error::Error>>(())
        };
        tokio::time::timeout(limit * 2, async {
            tokio::try_join!(
                async {
                    let end = serve_admitted(&mut server, admitted, &owner, IDLE_LIVENESS).await;
                    drop(server);
                    assert!(matches!(end, ConnectionEnd::AdmittedThenDisconnected(_)));
                    Ok(end)
                },
                watch,
            )
        }).await??;
        assert!(!owner.states.title_refresh.is_marked(fence.character_id));
        return Ok(());
    }
    let stage = match case {
        SavedHouseJoinCase::BeforeIssue => SavedHouseJoinPause::BeforeIssue,
        SavedHouseJoinCase::AccessLostAfterPlacement => SavedHouseJoinPause::AfterPlacement,
        _ => SavedHouseJoinPause::AfterCommit,
    };
    let barrier = Arc::new(SavedHouseJoinBarrier {
        stage,
        reached: Notify::new(),
        release: Notify::new(),
    });
    let release_holder = Notify::new();
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let budget = crate::durability::ROOT_RECOVERY_WINDOW;
    let deadline = tokio::time::Instant::now() + budget;
    let admit = JOIN_RECOVERY.scope(JoinRecovery::default(), async {
        let end = SAVED_HOUSE_JOIN_BARRIER
            .scope(
                Arc::clone(&barrier),
                admit_frame_by(
                    &mut server,
                    &frame,
                    &owner,
                    &Candidate(source_session),
                    deadline,
                ),
            )
            .await;
        drop(server);
        assert!(
            tokio::time::Instant::now() >= deadline,
            "the busy House join must use its holder budget",
        );
        let Err(ConnectionEnd::AdmittedThenDisconnected(ended)) = end else {
            return Err(format!("expected committed House expiry: {end:?}").into());
        };
        let pending = JOIN_RECOVERY
            .with(|join| join.take_pending())
            .ok_or("owner handoff")?;
        let house = pending
            .house
            .as_ref()
            .ok_or("exact pending House attempt")?;
        assert_eq!(pending.source.game_session_id, source_session);
        assert_eq!(pending.source.runtime_actor, ended.runtime_actor);
        assert_eq!(
            matches!(house.stage, HouseJoinStage::Issuing),
            stage == SavedHouseJoinPause::AfterCommit,
        );
        if stage == SavedHouseJoinPause::AfterPlacement {
            assert!(matches!(house.stage, HouseJoinStage::Committed(_)));
        }
        assert!(
            h.root.holder_contended(),
            "handoff does not read or wait for the holder"
        );
        release_holder.notify_one();
        Ok::<_, Box<dyn std::error::Error>>((ended, pending))
    });
    let block = async {
        barrier.reached.notified().await;
        h.root.await_ready().await?;
        let mut held = crate::gameplay_transport::fixture_checkout(h.root.checkout_ready())?;
        assert!(
            tokio::time::Instant::now() < deadline,
            "the House join must resume while it still has time to wait for the holder",
        );
        // Resume the real join while the holder is busy. Only the production
        // deadline can end its wait because we retain the holder through handoff.
        barrier.release.notify_one();
        release_holder.notified().await;
        assert_eq!(
            held.return_to_pool_observed_until(Instant::now() + budget)
                .await,
            sqlx::pool::PoolConnectionReturnDisposition::ReturnedToIdle,
        );
        Ok::<_, Box<dyn std::error::Error>>(())
    };
    let ((ended, mut pending), ()) = tokio::time::timeout(budget + Duration::from_secs(3), async {
        tokio::try_join!(admit, block)
    })
    .await??;
    let error = crate::gameplay_transport::tcp_tls::read_frame(&mut client).await?;
    let envelope = decode_wire_envelope(&error).map_err(debug)?;
    assert_eq!(envelope.connection_generation(), 0);
    assert_eq!(
        oteryn_protocol_oteryn::decode_protocol_error(envelope.payload())
            .map_err(debug)?
            .error_code,
        1051
    );
    assert!(
        matches!(crate::gameplay_transport::tcp_tls::read_frame(&mut client).await, Err(error) if error.kind() == std::io::ErrorKind::UnexpectedEof)
    );
    if case == SavedHouseJoinCase::AccessLostAfterPlacement {
        let house = pending.house.as_ref().ok_or("pending placement")?;
        let destination = GameSessionId::decode(&house.request.ack.session).map_err(debug)?;
        assert!(owner.runtime.lock().await.house_actor_state(
            ended.runtime_actor.ok_or("placed actor")?, destination,
        ).is_ok());
        let source = pending.source.game_session_id;
        let account = pending.source.controller.ok_or("source controller")?.account_id;
        assert_eq!(
            owner.states.premium_sessions.lock().map_err(debug)?.account_of(source),
            Some(account),
            "the interrupted source owned the Premium refresh registration",
        );
        let mut tx = h.pool.begin().await?;
        sqlx::query("SET LOCAL session_replication_role=replica").execute(&mut *tx).await?;
        let world = house.request.house.world_id();
        let key = house.request.house.house_key();
        let removed = sqlx::query("DELETE FROM game_house_acl_entries WHERE world_id=encode($1,'hex')::uuid AND house_key=$2 AND list_key='guest' AND character_id=encode($3,'hex')::uuid")
            .bind(world.as_bytes().as_slice()).bind(key).bind(id(41).as_slice())
            .execute(&mut *tx).await?;
        assert_eq!(removed.rows_affected(), 1);
        sqlx::query("UPDATE game_house_properties SET revision=revision+1,acl_revision=acl_revision+1 WHERE world_id=encode($1,'hex')::uuid AND house_key=$2")
            .bind(world.as_bytes().as_slice()).bind(key)
            .execute(&mut *tx).await?;
        tx.commit().await?;
        tokio::time::timeout(
            budget,
            crate::gameplay_transport::listener::control_loss_lifecycle(
                &owner,
                crate::gameplay_transport::listener::LostControl {
                    pending_join: Some(pending),
                    session: ended,
                    wait: Duration::ZERO,
                    reset: None,
                },
                &oteryn_foundation::CancellationToken::new(),
            ),
        ).await?;
        let store = FreshAdmissionStore::from_root(h.root.clone());
        assert_eq!(store.current_session(destination).await?.session_state(),
            crate::foundation::GameSessionState::Terminal);
        assert!(owner.runtime.lock().await.prove_player_session_absent(destination).map_err(debug)?.is_some());
        let registrations = owner.states.premium_sessions.lock().map_err(debug)?;
        assert_eq!(registrations.account_of(source), None);
        assert_eq!(registrations.account_of(destination), None);
        return Ok(());
    }
    if case == SavedHouseJoinCase::OccupiedAfterCommit {
        let house = pending.house.as_ref().ok_or("pending placement")?;
        let mut placement = house.placement.clone();
        let destination = GameSessionId::decode(&house.request.ack.session).map_err(debug)?;
        let receipt = h
            .root
            .house_transfer_recovery(destination)
            .await?
            .ok_or("receipt")?;
        placement.generation =
            crate::foundation::ScopeOwnershipGeneration::new(receipt.ack.scope_generation)
                .map_err(debug)?;
        placement.lease = crate::foundation::CharacterLease::new(
            crate::foundation::CharacterId::decode(&id(94)).map_err(debug)?,
            1,
        )
        .map_err(debug)?;
        let neighbor = GameSessionId::decode(&id(94)).map_err(debug)?;
        let neighbor_actor = owner
            .runtime
            .lock()
            .await
            .restore_transfer_actor(
                GameSessionId::decode(&id(95)).map_err(debug)?,
                neighbor,
                placement.lease,
                placement.position,
                Some(placement),
            )
            .map_err(debug)?;
        tokio::time::timeout(
            budget,
            crate::gameplay_transport::listener::control_loss_lifecycle(
                &owner,
                crate::gameplay_transport::listener::LostControl {
                    pending_join: Some(pending),
                    session: ended,
                    wait: Duration::ZERO,
                    reset: None,
                },
                &oteryn_foundation::CancellationToken::new(),
            ),
        ).await?;
        let store = FreshAdmissionStore::from_root(h.root.clone());
        assert_eq!(store.current_session(destination).await?.session_state(),
            crate::foundation::GameSessionState::Terminal);
        let runtime = owner.runtime.lock().await;
        assert_eq!(runtime.house_actor_state(neighbor_actor, neighbor).map_err(debug)?.position,
            crate::foundation::LocalPosition {
                x: receipt.placement.record.cell.x,
                y: receipt.placement.record.cell.y,
                floor: receipt.placement.record.cell.floor,
            });
        assert!(runtime.prove_player_session_absent(ended.game_session_id).map_err(debug)?.is_some());
        return Ok(());
    }
    let recovered = if case == SavedHouseJoinCase::ReadWaiting {
        let house = &pending.house.as_ref().ok_or("pending house")?.request.house;
        let mut blocker = h.pool.begin().await?;
        let pid: i32 = sqlx::query_scalar("SELECT pg_backend_pid()").fetch_one(&mut *blocker).await?;
        sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended('oteryn:house-items:'||encode($1,'hex')::uuid::text||':'||$2,0))")
            .bind(house.world_id().as_bytes().as_slice()).bind(house.house_key())
            .execute(&mut *blocker).await?;
        let mut settle = std::pin::pin!(owner.settle_unpublished_join(&mut pending, ended));
        let waiting = async {
            loop {
                let blocked: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM pg_locks WHERE NOT granted AND $1=ANY(pg_blocking_pids(pid)))")
                    .bind(pid).fetch_one(&h.pool).await?;
                if blocked {
                    return Ok::<_, sqlx::Error>(());
                }
                tokio::task::yield_now().await;
            }
        };
        tokio::select! {
            result = settle.as_mut() => return Err(format!("recovery ended before its collision read: {result:?}").into()),
            result = tokio::time::timeout(crate::durability::DB_PASS_DEADLINE, waiting) => result??,
        }
        assert!(owner.runtime.try_lock().is_ok(), "the SQL wait must leave runtime open for movement");
        let lane = tokio::time::timeout(Duration::from_millis(150), owner.optional_spell_lane_permit())
            .await?
            .ok_or("the SQL wait must leave the spell lane open")?;
        drop(lane);
        blocker.rollback().await?;
        settle.await
    } else {
        owner.settle_unpublished_join(&mut pending, ended).await
    }
    .map_err(|()| "House recovery")?;
    let house = pending.house.as_ref().ok_or("expected operation")?;
    assert_eq!(
        recovered.runtime_actor, ended.runtime_actor,
        "recovery reuses the original actor"
    );
    if after_commit {
        assert_eq!(
            recovered.game_session_id.as_bytes(),
            &house.request.ack.session
        );
        let receipt = h
            .root
            .house_transfer_recovery(recovered.game_session_id)
            .await?
            .ok_or("committed receipt")?;
        assert_eq!(receipt.ack.transfer, house.request.ack.transfer);
        if matches!(
            case,
            SavedHouseJoinCase::RecoveryHolderBusy | SavedHouseJoinCase::RecoveryCollisionBusy
        ) {
            assert!(receipt.admission_restore && !receipt.started);
        }
    } else {
        assert_eq!(recovered.game_session_id, source_session);
        assert!(
            h.root
                .house_transfer_recovery(source_session)
                .await?
                .is_none()
        );
    }
    if matches!(
        case,
        SavedHouseJoinCase::RecoveryHolderBusy | SavedHouseJoinCase::RecoveryCollisionBusy
    ) {
        use crate::gameplay_transport::house_transfer::{
            RECOVERED_HOUSE_TEST_BARRIER, RecoveredHouseTestBarrier,
        };
        let token = RecoverySource::token(7)?;
        let barrier = Arc::new(RecoveredHouseTestBarrier::default());
        let mut resume = std::pin::pin!(RECOVERED_HOUSE_TEST_BARRIER.scope(
            barrier.clone(),
            resume_same_session(
                &owner,
                recovered.game_session_id,
                &token,
                10,
                recovered.continuity.selected_capabilities.as_slice(),
            ),
        ));
        wait_for_resume_barrier(resume.as_mut(), &barrier.committed).await?;
        barrier.read_current.notify_one();
        wait_for_resume_barrier(resume.as_mut(), &barrier.installing).await?;
        if case == SavedHouseJoinCase::RecoveryCollisionBusy {
            let runtime = owner.runtime.lock().await;
            barrier.install.notify_one();
            wait_for_resume_barrier(resume.as_mut(), &barrier.collision_busy).await?;
            drop(runtime);
        } else {
            let mut held = crate::gameplay_transport::fixture_checkout(h.root.checkout_ready())?;
            barrier.install.notify_one();
            let pending = std::future::poll_fn(|cx| {
                std::task::Poll::Ready(std::future::Future::poll(resume.as_mut(), cx).is_pending())
            })
            .await;
            assert!(
                pending,
                "a refused holder checkout must keep committed House installation pending"
            );
            assert_eq!(
                held.return_to_pool_observed_until(Instant::now() + budget)
                    .await,
                sqlx::pool::PoolConnectionReturnDisposition::ReturnedToIdle,
            );
        }
        let replacement = resume.await?;
        assert_eq!(replacement.runtime_actor, recovered.runtime_actor);
        assert_eq!(
            replacement.continuity.connection_generation,
            recovered.continuity.connection_generation + 1,
        );
    }
    if case == SavedHouseJoinCase::OtherContentRecovery {
        // The committed handoff loses its acknowledgement across another release.
        save_house_row_under_other_content(h, false).await?;
        let token = RecoverySource::token(7)?;
        let replacement = Box::pin(resume_same_session(
            &owner,
            recovered.game_session_id,
            &token,
            10,
            recovered.continuity.selected_capabilities.as_slice(),
        ))
        .await?;
        assert_eq!(replacement.runtime_actor, recovered.runtime_actor);
        assert_eq!(
            replacement.continuity.connection_generation,
            recovered.continuity.connection_generation + 1,
        );
        eprintln!("SAVED_HOUSE_OTHER_CONTENT_RECOVERY POSTGRES_CASE_COMPLETED");
    }
    let active: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_durability_reconnect_sessions WHERE session_state = 2",
    )
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(
        active, 1,
        "the committed join has exactly one current controller"
    );
    Ok(())
}
