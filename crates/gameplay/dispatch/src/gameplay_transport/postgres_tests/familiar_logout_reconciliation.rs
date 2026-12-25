//! The original familiar clean end must settle before logout or loss can pass its guard.
use super::kill_reward_e2e_fixtures::scenario_thread::{self, pin_future};
use super::*;
use crate::durability::character_familiar::{FamiliarCleanEndResolution, FamiliarStateOccurrence};
use crate::durability::fresh_admission::ExpiredLossReleaseV1;
use crate::foundation::{CharacterId, CharacterLease, GameSessionState};
use crate::gameplay_transport::actor_spell::{FamiliarActorEnd, FamiliarLogoutSave};
use crate::gameplay_transport::connection::{
    ControlLossResult, FreshAdmissionAuthority, LogoutReply,
};
use oteryn_protocol_oteryn::logout::LogoutResult;

#[test]
fn familiar_logout_waits_for_holder_after_clean_end_commit_postgres() -> TestResult {
    scenario(true, Finish::BusyVerification)
}

#[test]
fn familiar_logout_committed_unknown_retries_logout_without_replaying_write_postgres() -> TestResult
{
    scenario(true, Finish::Logout)
}

#[test]
fn familiar_logout_uncommitted_busy_retries_logout_after_proven_absence_postgres() -> TestResult {
    scenario(false, Finish::Logout)
}

// Keep the existing loss regression name for test-list continuity. A committed
// clean end now observes Terminal when the loss path asks for reconnect grace.
#[test]
fn familiar_logout_committed_unknown_allows_loss_and_grace_without_replay_postgres() -> TestResult {
    scenario(true, Finish::Loss)
}

#[test]
fn familiar_kept_logout_queues_for_holder_before_later_foreground_checkout_postgres() -> TestResult
{
    scenario(true, Finish::ContendedLoss)
}

#[test]
fn familiar_logout_uncommitted_busy_allows_loss_and_exact_grace_reconciliation_postgres()
-> TestResult {
    scenario(false, Finish::Loss)
}

#[test]
fn familiar_logout_reconciliation_keeps_stale_and_terminal_original_postgres() -> TestResult {
    scenario(true, Finish::Terminal)
}

#[test]
fn familiar_logout_reconciliation_keeps_retired_scope_original_postgres() -> TestResult {
    scenario(true, Finish::RetiredOwner)
}

#[test]
fn logout_training_refusal_releases_kill_hold_before_retry_postgres() -> TestResult {
    scenario(false, Finish::TrainingRefused)
}

#[test]
fn logout_retries_busy_offline_training_fence_and_releases_postgres() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    drop(admin);
    scenario(false, Finish::TrainingHolderBusy)
}

#[test]
fn logout_retries_busy_familiar_fence_and_releases_postgres() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    scenario(false, Finish::ReleaseFenceBusy("release_familiar_fence"))
}

#[test]
fn familiar_save_waits_for_a_busy_holder_before_its_write_postgres() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    scenario(false, Finish::SaveReadsBusy)
}

#[test]
fn logout_retries_busy_kill_reward_fence_and_releases_postgres() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    scenario(false, Finish::ReleaseFenceBusy("release_kill_reward_fence"))
}

#[test]
fn s04b_logout_waits_for_inventory_capacity_holder_postgres() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    scenario(false, Finish::InventoryCapacityHolderBusy)
}

#[derive(Clone, Copy)]
enum Finish {
    BusyVerification,
    Logout,
    Loss,
    ContendedLoss,
    TrainingRefused,
    TrainingHolderBusy,
    InventoryCapacityHolderBusy,
    ReleaseFenceBusy(&'static str),
    SaveReadsBusy,
    Terminal,
    RetiredOwner,
}

fn scenario(committed: bool, finish: Finish) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    scenario_thread::run_async_with_stack(scenario_thread::LARGE_STACK_BYTES, async move |admin| {
        let name = match (committed, finish) {
            (_, Finish::BusyVerification) => "familiar_logout_busy_verification",
            (true, Finish::Logout) => "familiar_logout_known_retry",
            (false, Finish::Logout) => "familiar_logout_absent_retry",
            (true, Finish::Loss) => "familiar_logout_known_loss",
            (false, Finish::Loss) => "familiar_logout_absent_loss",
            (_, Finish::ContendedLoss) => "familiar_logout_contended_loss",
            (_, Finish::TrainingRefused) => "logout_training_kill_hold",
            (_, Finish::TrainingHolderBusy) => "logout_training_holder_busy",
            (_, Finish::InventoryCapacityHolderBusy) => "logout_inventory_capacity_holder_busy",
            (_, Finish::ReleaseFenceBusy(stage)) => stage,
            (_, Finish::SaveReadsBusy) => "familiar_save_reads_busy",
            (_, Finish::Terminal) => "familiar_logout_terminal",
            (_, Finish::RetiredOwner) => "familiar_logout_retired",
        };
        let h = Harness::create_with_admission_seed(admin, name, true, false).await?;
        prepare_current_session(&h).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let world = fence(1)?.runtime_scope.world_id();
        let (generation, pin) =
            death_ml_loss_composed_fixtures::production_generation_with_pin(world, "content-1")?;
        let active = generation.active().ok_or("active generation")?;
        let spells = active
            .native_gameplay()
            .ok_or("native gameplay")?
            .spell_book()
            .clone();
        let room = pin.qualified_room().clone();
        let (channel_pin, _, _, _) = pin.into_channel_parts();
        let deps = Dependencies::with_content(channel_pin, room, spells)?;
        let mut owner = deps.owner(&h, &authority);
        owner.active_generation = Some(active);
        deps.initialize(&owner).await;
        let actor = deps.actor;
        let session = deps.admitted.game_session_id;
        let controller = deps.admitted.controller.ok_or("controller")?;
        {
            let mut runtime = owner.runtime.lock().await;
            runtime
                .initialize_first_entry_position(actor)
                .map_err(debug)?;
            runtime
                .bind_attacker_lease(
                    actor,
                    session,
                    CharacterLease::new(CharacterId::decode(&id(41)).map_err(debug)?, 2)
                        .map_err(debug)?,
                )
                .map_err(debug)?;
            assert!(
                runtime
                    .owned_companions(actor, session)
                    .map_err(debug)?
                    .is_empty()
            );
        }
        track(&owner, &deps)?;
        // Production content enables graceful training settlement, whose caller
        // must carry the independently current session, lease and scope fence.
        let mut admitted = deps.admitted;
        admitted.item_fence = Some(
            death_ml_loss_composed_fixtures::current_fence(&owner, session)
                .await?
                .item_fence(),
        );
        let store = FreshAdmissionStore::from_root(h.root.clone());

        if matches!(finish, Finish::SaveReadsBusy) {
            use std::future::{Future, poll_fn};
            use std::task::Poll;

            // The save's own reads wait: refusing one restarts the whole release attempt.
            let held = h.root.issue_ready_semantic_pass().await?;
            {
                let mut save = std::pin::pin!(pin_future(|| owner.save_familiar_logout(
                    actor,
                    session,
                    FamiliarActorEnd::Logout(controller.transport, 1),
                )));
                assert!(
                    poll_fn(|cx| Poll::Ready(save.as_mut().poll(cx)))
                        .await
                        .is_pending()
                );
                held.run(|_, _| Box::pin(async { Ok(()) })).await?;
                assert_ne!(
                    save.await,
                    FamiliarLogoutSave::Unknown,
                    "a busy holder before the write must not end the save"
                );
            }
            drop(owner);
            drop(authority);
            drop(seal);
            return h.cleanup().await;
        }

        if let Finish::ReleaseFenceBusy(stage) = finish {
            use crate::gameplay_transport::logout::{DURABILITY_RETRY_BARRIER, RetryBarrier};
            use std::future::{Future, poll_fn};
            use std::task::Poll;
            use std::time::Duration;

            let barrier = RetryBarrier::default();
            let reply = tokio::time::timeout(Duration::from_secs(10), async {
                let mut logout = std::pin::pin!(DURABILITY_RETRY_BARRIER.scope(
                    (stage, std::cell::Cell::new(Some(barrier.clone()))),
                    pin_future(|| owner.logout_command(admitted, admitted.continuity.next_command_id)),
                ));
                tokio::select! {
                    () = barrier.0.notified() => {}
                    reply = &mut logout => return Err(format!("logout ended before {stage}: {reply:?}").into()),
                }
                let held = h.root.issue_ready_semantic_pass().await?;
                barrier.1.notify_one();
                assert!(poll_fn(|cx| Poll::Ready(logout.as_mut().poll(cx))).await.is_pending());
                held.run(|_, _| Box::pin(async { Ok(()) })).await?;
                Ok::<_, Box<dyn std::error::Error>>(logout.await)
            })
            .await??;
            assert_eq!(reply, LogoutReply::Result(LogoutResult::Accepted));
            assert_eq!(
                store.current_session(session).await?.session_state(),
                GameSessionState::Terminal
            );
            if stage == "release_familiar_fence" {
                assert_eq!(receipt_count_for(&h, None).await?, 1);
            }
            drop(owner);
            drop(authority);
            drop(seal);
            return h.cleanup().await;
        }

        if matches!(finish, Finish::InventoryCapacityHolderBusy) {
            use crate::gameplay_transport::condition_persistence::BEFORE_CONDITION_CHECKPOINT;
            use crate::gameplay_transport::item_ref_admission::NativeItemWeights;
            use std::future::{Future, poll_fn};
            use std::sync::Arc;
            use std::task::Poll;
            use std::time::Duration;
            use tokio::sync::Notify;

            let barrier = Arc::new((Notify::new(), Notify::new()));
            let reply = tokio::time::timeout(Duration::from_secs(10), async {
                let mut logout = std::pin::pin!(BEFORE_CONDITION_CHECKPOINT.scope(
                    Arc::clone(&barrier),
                    owner.logout_command(admitted, admitted.continuity.next_command_id),
                ));
                tokio::select! {
                    () = barrier.0.notified() => {}
                    reply = &mut logout => return Err(format!("logout ended before condition checkpoint: {reply:?}").into()),
                }

                let mut lock = h.pool.begin().await?;
                sqlx::query("LOCK TABLE game_character_roots IN ACCESS EXCLUSIVE MODE")
                    .execute(&mut *lock)
                    .await?;
                let weights = NativeItemWeights(active.native_gameplay().ok_or("native item weights")?);
                let mut capacity = std::pin::pin!(h.root.read_inventory_capacity(
                    &authority,
                    &h.node,
                    admitted.item_fence.ok_or("current item fence")?,
                    None,
                    &weights,
                ));
                assert!(poll_fn(|cx| Poll::Ready(capacity.as_mut().poll(cx))).await.is_pending());
                assert!(!h.root.is_ready(), "the real capacity read must hold the checkout");
                barrier.1.notify_one();
                assert!(poll_fn(|cx| Poll::Ready(logout.as_mut().poll(cx))).await.is_pending());
                lock.rollback().await?;
                assert!(capacity.await?.is_some(), "the capacity read must complete");
                Ok::<_, Box<dyn std::error::Error>>(logout.await)
            })
            .await??;
            assert_eq!(reply, LogoutReply::Result(LogoutResult::Accepted));
            assert_eq!(
                store.current_session(session).await?.session_state(),
                GameSessionState::Terminal
            );
            drop(owner);
            drop(authority);
            drop(seal);
            return h.cleanup().await;
        }

        if matches!(finish, Finish::TrainingHolderBusy) {
            use crate::gameplay_transport::loop_training::TRAINING_RELEASE_FENCE_BARRIER;
            use std::future::{Future, poll_fn};
            use std::sync::Arc;
            use std::task::Poll;
            use std::time::Duration;
            use tokio::sync::Notify;

            let barrier = Arc::new((Notify::new(), Notify::new()));
            let reply = tokio::time::timeout(Duration::from_secs(10), async {
                let mut logout = std::pin::pin!(
                    TRAINING_RELEASE_FENCE_BARRIER.scope(barrier.clone(), owner.logout(admitted)),
                );
                tokio::select! {
                    () = barrier.0.notified() => {}
                    reply = &mut logout => return Err(format!("logout ended before the training fence: {reply:?}").into()),
                }
                let held = crate::gameplay_transport::fixture_checkout(
                    h.root.checkout_semantic_pass(),
                )?;
                barrier.1.notify_one();
                assert!(
                    poll_fn(|cx| Poll::Ready(logout.as_mut().poll(cx)))
                        .await
                        .is_pending(),
                    "logout must wait when the training fence checkout is busy"
                );
                held.run(|_, _| Box::pin(async { Ok(()) })).await?;
                TestResult::Ok(logout.await)
            })
            .await??;
            assert_eq!(
                reply,
                LogoutReply::Result(LogoutResult::Accepted),
                "temporary holder contention must not refuse the first logout"
            );
            assert_eq!(
                store.current_session(session).await?.session_state(),
                GameSessionState::Terminal
            );
            let markers: i64 = sqlx::query_scalar(
                "SELECT count(*) FROM game_character_training_markers \
                 WHERE game_session_id=encode($1,'hex')::uuid AND cause='logout'",
            )
            .bind(session.as_bytes().as_slice())
            .fetch_one(&h.pool)
            .await?;
            assert_eq!(markers, 1, "logout commits its training marker once");
            drop(owner);
            drop(authority);
            drop(seal);
            return h.cleanup().await;
        }

        if matches!(finish, Finish::BusyVerification) {
            use crate::gameplay_transport::logout::{DURABILITY_RETRY_BARRIER, RetryBarrier};
            use crate::gameplay_transport::{HOLDER_TICKET_REGISTERED, fixture_checkout};

            let reply = {
                let committed = RetryBarrier::default();
                let queued = std::sync::Arc::new(tokio::sync::Notify::new());
                let logout = crate::durability::DurabilityRoot::with_holder_owner(
                    HOLDER_TICKET_REGISTERED.scope(
                        queued.clone(),
                        DURABILITY_RETRY_BARRIER.scope(
                            ("familiar_logout_committed", std::cell::Cell::new(Some(committed.clone()))),
                            pin_future(|| owner.logout_session(admitted)),
                        ),
                    ),
                );
                tokio::pin!(logout);
                tokio::select! {
                    reply = &mut logout => return Err(format!("logout ended before clean-end commit: {reply:?}").into()),
                    () = committed.0.notified() => {}
                }
                assert_eq!(receipt_count_for(&h, None).await?, 1);

                let held = fixture_checkout(h.root.checkout_semantic_pass())?;
                committed.1.notify_one();
                tokio::select! {
                    reply = &mut logout => return Err(format!("logout ended on a busy verification checkout: {reply:?}").into()),
                    () = queued.notified() => {}
                }
                held.run(|_, _| Box::pin(async { Ok(()) })).await?;
                logout.await
            };
            assert_eq!(reply, LogoutReply::Result(LogoutResult::Accepted));
            assert_eq!(receipt_count_for(&h, None).await?, 1);
            assert_eq!(
                store.current_session(session).await?.session_state(),
                GameSessionState::Terminal,
            );
            eprintln!("FAMILIAR_LOGOUT_VERIFY committed once, waited for holder, and ended the session");
            drop(owner);
            drop(authority);
            drop(seal);
            return h.cleanup().await;
        }

        // This is the real logout producer and its minted transition, with no
        // physical familiar. Hide only a real commit acknowledgement, or hold
        // the real root precisely after retention and before the write attempt.
        let (first, writes) = owner
            .test_familiar_clean_end_probe(
                pin_future(|| owner.logout_session(admitted)),
                Some(committed),
            )
            .await;
        assert_eq!(
            first,
            if committed {
                LogoutReply::Unknown
            } else {
                LogoutReply::Result(LogoutResult::Busy)
            }
        );
        assert_eq!(
            writes, 1,
            "the first logout reaches the real familiar writer"
        );
        let original = {
            let states = owner.states.spell_states.lock().await;
            assert_eq!(states.pending_familiar_logouts.len(), 1);
            states.pending_familiar_logouts[0].clone()
        };
        let (end, original_fence, request) = original.test_original();
        let FamiliarActorEnd::Logout(transport, attempt) = end else {
            return Err("the original must belong to logout".into());
        };
        assert_eq!(transport, controller.transport);
        assert!(attempt > 0);
        assert_eq!(
            receipt_count_for(&h, None).await?,
            if committed { 1 } else { 0 }
        );
        assert_eq!(
            store.current_session(session).await?.session_state(),
            GameSessionState::Active
        );
        let live = {
            let runtime = owner.runtime.lock().await;
            owner
                .states
                .spell_states
                .lock()
                .await
                .get(&runtime, actor, session)
                .ok_or("live player")?
                .clone()
        };

        // Neither a missing holder nor another actor end is proof that this
        // original disappeared. Both must leave its exact snapshot retained.
        let held = crate::gameplay_transport::fixture_checkout(h.root.checkout_semantic_pass())?;
        assert!(
            !owner
                .reconcile_pending_familiar_logout(actor, session)
                .await
        );
        assert_eq!(
            owner
                .states
                .spell_states
                .lock()
                .await
                .pending_familiar_logouts,
            vec![original.clone()]
        );
        held.run(|_, _| Box::pin(async { Ok(()) })).await?;
        let other_end =
            FamiliarActorEnd::Logout(transport, attempt.checked_add(1).ok_or("attempt overflow")?);
        let (other, writes) = owner
            .test_familiar_clean_end_probe(
                pin_future(|| owner.save_familiar_logout(actor, session, other_end)),
                None,
            )
            .await;
        assert_eq!(other, FamiliarLogoutSave::Unknown);
        assert_eq!(writes, 0);
        assert_eq!(
            owner
                .states
                .spell_states
                .lock()
                .await
                .pending_familiar_logouts,
            vec![original.clone()]
        );

        if matches!(finish, Finish::Terminal | Finish::RetiredOwner) {
            assert!(matches!(
                h.root
                    .reconcile_familiar_clean_end(&authority, original_fence, request.clone(),)
                    .await
                    .map_err(debug)?,
                FamiliarCleanEndResolution::Committed(_)
            ));
            // Historical success must not erase an original whose lease is no
            // longer the independently current one.
            let mut stale = original.clone();
            let mut stale_fence = original_fence;
            stale_fence.character_lease_generation = stale_fence
                .character_lease_generation
                .checked_add(1)
                .ok_or("lease overflow")?;
            stale.test_set_fence(stale_fence);
            owner
                .states
                .spell_states
                .lock()
                .await
                .pending_familiar_logouts[0] = stale.clone();
            assert!(
                !owner
                    .reconcile_pending_familiar_logout(actor, session)
                    .await
            );
            assert_eq!(
                owner
                    .states
                    .spell_states
                    .lock()
                    .await
                    .pending_familiar_logouts,
                vec![stale]
            );
            owner
                .states
                .spell_states
                .lock()
                .await
                .pending_familiar_logouts[0] = original.clone();
            match finish {
                Finish::Terminal => {
                    assert!(matches!(
                        store
                            .release_logout_session(
                                session,
                                &crate::gameplay_transport::canonical_uuid(&controller.account_id),
                                transport,
                            )
                            .await?,
                        ExpiredLossReleaseV1::Released { .. }
                    ));
                    assert_eq!(
                        store.current_session(session).await?.session_state(),
                        GameSessionState::Terminal
                    );
                }
                Finish::RetiredOwner => {
                    owner.runtime.lock().await.retire_owner_cycle();
                    assert!(owner.runtime.lock().await.owner_fence().is_err());
                    assert_eq!(
                        store.current_session(session).await?.session_state(),
                        GameSessionState::Active
                    );
                }
                Finish::BusyVerification
                | Finish::Logout
                | Finish::Loss
                | Finish::ContendedLoss
                | Finish::TrainingRefused
                | Finish::TrainingHolderBusy
                | Finish::InventoryCapacityHolderBusy
                | Finish::ReleaseFenceBusy(_)
                | Finish::SaveReadsBusy => {
                    return Err("not a refusal case".into());
                }
            }
            assert!(
                !owner
                    .reconcile_pending_familiar_logout(actor, session)
                    .await
            );
            assert_eq!(
                owner
                    .states
                    .spell_states
                    .lock()
                    .await
                    .pending_familiar_logouts,
                vec![original]
            );
            assert_eq!(receipt_count_for(&h, Some(request.occurrence)).await?, 1);
            drop(owner);
            drop(authority);
            drop(seal);
            return h.cleanup().await;
        }

        match finish {
            Finish::ContendedLoss => {
                let holder =
                    crate::gameplay_transport::fixture_checkout(h.root.checkout_semantic_pass())?;
                let registered = std::sync::Arc::new(tokio::sync::Notify::new());
                let finishing = crate::gameplay_transport::HOLDER_TICKET_REGISTERED.scope(
                    std::sync::Arc::clone(&registered),
                    crate::durability::DurabilityRoot::with_holder_owner(pin_future(|| {
                        owner.lose_control(admitted, Duration::ZERO, None)
                    })),
                );
                tokio::pin!(finishing);
                tokio::select! {
                    registered = tokio::time::timeout(Duration::from_secs(1), registered.notified()) => registered?,
                    result = &mut finishing => return Err(format!("kept logout ended before ticket registration: {result:?}").into()),
                }
                holder.run(|_, _| Box::pin(async { Ok(()) })).await?;
                assert!(
                    h.root.holder_contended(),
                    "returned holder must be reserved for logout"
                );
                assert!(matches!(
                    crate::gameplay_transport::fixture_checkout(h.root.checkout_semantic_pass()),
                    Err(crate::durability::DurabilityError::RootNotReady)
                ));
                assert_eq!(finishing.await, ControlLossResult::Terminal);
                eprintln!("FAMILIAR_KEPT_LOGOUT_FIFO POSTGRES_CASE_COMPLETED");
            }
            Finish::Logout | Finish::Loss if committed => {
                let (loss, writes) = owner
                    .test_familiar_clean_end_probe(
                        pin_future(|| owner.lose_control(admitted, Duration::ZERO, None)),
                        None,
                    )
                    .await;
                assert_eq!(loss, ControlLossResult::Terminal);
                assert_eq!(writes, 0);
            }
            Finish::Logout => {
                let (reply, writes) = owner
                    .test_familiar_clean_end_probe(
                        pin_future(|| owner.logout_session(admitted)),
                        None,
                    )
                    .await;
                assert_eq!(reply, LogoutReply::Result(LogoutResult::Accepted));
                assert_eq!(writes, if committed { 0 } else { 1 });
            }
            Finish::TrainingHolderBusy
            | Finish::InventoryCapacityHolderBusy
            | Finish::ReleaseFenceBusy(_)
            | Finish::SaveReadsBusy => {
                return Err("training holder case already finished".into());
            }
            Finish::TrainingRefused => {
                let principal = (session, original_fence.character_lease_generation);
                assert_eq!(
                    owner.states.attack.lock().await.kills().holders(principal),
                    None
                );
                // Deliberately omit the admission binding to refuse training
                // preparation after the real familiar save and kill seal. A
                // failed authority read reaches this same precommit None branch.
                let mut unbound = admitted;
                unbound.item_fence = None;
                let (reply, writes) = owner
                    .test_familiar_clean_end_probe(
                        pin_future(|| owner.logout_session(unbound)),
                        None,
                    )
                    .await;
                assert_eq!(reply, LogoutReply::Unknown);
                assert_eq!(
                    writes, 1,
                    "this retry must reach the writer after the kill seal"
                );
                assert_eq!(receipt_count_for(&h, None).await?, 1);
                assert!(
                    owner
                        .states
                        .spell_states
                        .lock()
                        .await
                        .pending_familiar_logouts
                        .is_empty(),
                    "the real familiar save must be known before training refuses"
                );
                assert_eq!(
                    store.current_session(session).await?.session_state(),
                    GameSessionState::Active
                );
                {
                    let attack = owner.states.attack.lock().await;
                    assert_eq!(attack.kills().holders(principal), None);
                    assert_eq!(attack.kills().parked(principal), None);
                }
                // The terminal release takes over the fence without replaying
                // the familiar write or requiring the client to retry logout.
                let (loss, writes) = owner
                    .test_familiar_clean_end_probe(
                        pin_future(|| owner.lose_control(admitted, Duration::ZERO, None)),
                        None,
                    )
                    .await;
                assert_eq!(loss, ControlLossResult::Terminal);
                assert_eq!(writes, 0);
            }
            Finish::Loss => {
                let (loss, writes) = owner
                    .test_familiar_clean_end_probe(
                        pin_future(|| owner.lose_control(admitted, Duration::ZERO, None)),
                        None,
                    )
                    .await;
                assert_eq!(loss, ControlLossResult::Recorded);
                assert_eq!(
                    writes, 0,
                    "loss reconciles; it cannot replay the logout write"
                );
                assert!(
                    owner
                        .states
                        .spell_states
                        .lock()
                        .await
                        .pending_familiar_logouts
                        .is_empty()
                );
                let current = store.current_session(session).await?;
                assert_eq!(current.session_state(), GameSessionState::Reconnectable);
                assert_eq!(
                    current
                        .current_control_loss_epoch()
                        .ok_or("loss epoch")?
                        .get(),
                    1
                );
                // Loss suspends the Monk evaluation schedule until recovery
                // reinitializes it. Compare the entire snapshot with only
                // that required transition applied.
                let mut detached = live;
                detached.detach();
                {
                    let runtime = owner.runtime.lock().await;
                    assert_eq!(
                        owner
                            .states
                            .spell_states
                            .lock()
                            .await
                            .get(&runtime, actor, session),
                        Some(&detached)
                    );
                }
                let wait = Duration::from_secs(
                    u64::try_from(crate::gameplay_transport::SAME_SESSION_GRACE_SECONDS)? + 30,
                );
                // If logout never wrote, this is the first genuine clean end.
                // Its own lost acknowledgement must also reconcile under the
                // original grace epoch, without sending the write a second time.
                let (released, writes) = tokio::time::timeout(
                    wait,
                    owner.test_familiar_clean_end_probe(
                        pin_future(|| owner.release_after_grace(admitted)),
                        Some(true),
                    ),
                )
                .await?;
                assert_eq!(released, GraceExpiryResult::Released);
                assert_eq!(writes, if committed { 0 } else { 1 });
            }
            Finish::BusyVerification | Finish::Terminal | Finish::RetiredOwner => return Err("not a release case".into()),
        }
        assert_eq!(
            store.current_session(session).await?.session_state(),
            GameSessionState::Terminal
        );
        assert!(
            owner
                .states
                .spell_states
                .lock()
                .await
                .pending_familiar_logouts
                .is_empty()
        );
        assert_eq!(
            receipt_count_for(&h, None).await?,
            1,
            "exactly one durable clean end"
        );
        assert_eq!(
            receipt_count_for(&h, Some(request.occurrence)).await?,
            if committed { 1 } else { 0 }
        );
        drop(owner);
        drop(authority);
        drop(seal);
        h.cleanup().await
    })
}

async fn receipt_count_for(
    h: &Harness,
    occurrence: Option<FamiliarStateOccurrence>,
) -> TestResult<i64> {
    Ok(sqlx::query_scalar(
        "SELECT count(*) FROM game_character_familiar_receipts
         WHERE character_id=encode($1,'hex')::uuid
           AND ($2::bytea IS NULL OR familiar_occurrence_id=encode($2,'hex')::uuid)",
    )
    .bind(id(41).as_slice())
    .bind(occurrence.as_ref().map(|v| v.as_bytes().as_slice()))
    .fetch_one(&h.pool)
    .await?)
}
