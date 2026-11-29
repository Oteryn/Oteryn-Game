//! The original familiar clean end must settle before logout or loss can pass its guard.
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
fn familiar_logout_committed_unknown_retries_logout_without_replaying_write_postgres() -> TestResult
{
    scenario(true, Finish::Logout)
}

#[test]
fn familiar_logout_uncommitted_busy_retries_logout_after_proven_absence_postgres() -> TestResult {
    scenario(false, Finish::Logout)
}

#[test]
fn familiar_logout_committed_unknown_allows_loss_and_grace_without_replay_postgres() -> TestResult {
    scenario(true, Finish::Loss)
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
    scenario(false, Finish::HolderBusy("offline_training"))
}

#[test]
fn w12_logout_retries_offline_training_revision_after_session_read_postgres() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    drop(admin);
    scenario(false, Finish::HolderBusy("offline_training_revision"))
}

#[test]
fn logout_retries_busy_condition_checkpoint_and_releases_postgres() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    drop(admin);
    scenario(false, Finish::HolderBusy("conditions"))
}

#[test]
fn logout_retries_busy_kill_reward_fence_and_releases_postgres() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    drop(admin);
    scenario(false, Finish::HolderBusy("kill_rewards"))
}

#[test]
fn logout_retries_busy_familiar_fence_and_releases_postgres() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    drop(admin);
    scenario(false, Finish::HolderBusy("familiar"))
}

#[test]
fn logout_retries_busy_familiar_write_and_releases_postgres() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    drop(admin);
    scenario(false, Finish::HolderBusy("familiar_write"))
}

#[test]
fn s03_logout_waits_for_monster_profile_background_holder_postgres() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    drop(admin);
    scenario(false, Finish::HolderBusy("monster_profile_holder"))
}

#[test]
fn s04b_logout_waits_for_inventory_capacity_holder_postgres() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    drop(admin);
    scenario(false, Finish::HolderBusy("inventory_capacity_holder"))
}

#[test]
fn logout_retries_busy_training_release_fence_and_releases_postgres() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    drop(admin);
    scenario(false, Finish::TrainingHolderBusy)
}

#[derive(Clone, Copy)]
enum Finish {
    Logout,
    Loss,
    TrainingRefused,
    HolderBusy(&'static str),
    TrainingHolderBusy,
    Terminal,
    RetiredOwner,
}

fn scenario(committed: bool, finish: Finish) -> TestResult {
    // This helper owns a 64 MiB scenario thread and skips only route-less lanes.
    kill_reward_e2e_fixtures::scenario_thread::run_async(async move |admin| {
        let name = match (committed, finish) {
            (true, Finish::Logout) => "familiar_logout_known_retry",
            (false, Finish::Logout) => "familiar_logout_absent_retry",
            (true, Finish::Loss) => "familiar_logout_known_loss",
            (false, Finish::Loss) => "familiar_logout_absent_loss",
            (_, Finish::TrainingRefused) => "logout_training_kill_hold",
            (_, Finish::HolderBusy(stage)) => stage,
            (_, Finish::TrainingHolderBusy) => "logout_training_holder_busy",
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

        if let Finish::HolderBusy(stage) = finish {
            use crate::gameplay_transport::logout::LOGOUT_CHECKOUT_BARRIER;
            use std::cell::Cell;
            use std::future::{Future, poll_fn};
            use std::sync::Arc;
            use std::task::Poll;
            use std::time::Duration;
            use tokio::sync::Notify;

            let barrier = Arc::new((Notify::new(), Notify::new()));
            let checkout = match stage {
                "monster_profile_holder" => "conditions",
                "inventory_capacity_holder" => "kill_rewards",
                _ => stage,
            };
            let reply = tokio::time::timeout(Duration::from_secs(10), async {
                let profile_checkout = if stage == "monster_profile_holder" {
                    use crate::durability::DurabilityRoot;
                    h.root.await_ready().await?;
                    let (ready, ready_rx) = tokio::sync::oneshot::channel();
                    let (start, start_rx) = tokio::sync::oneshot::channel();
                    let (checkout, checkout_rx) = tokio::sync::oneshot::channel();
                    let root = h.root.clone();
                    let profile_turn = tokio::spawn(async move {
                        DurabilityRoot::with_background_holder(root.with_background_operation(async {
                            // The profile turn already has its background grant
                            // when logout begins. Like the real owner, it may
                            // take a further pass using that same grant.
                            let Ok(first) = root.try_issue_background_semantic_pass() else { return; };
                            if first.run(|_, _| Box::pin(async { Ok(()) })).await.is_ok()
                                && ready.send(()).is_ok()
                                && start_rx.await.is_ok()
                            {
                                let _ = checkout.send(root.try_issue_background_semantic_pass());
                            }
                        })).await;
                    });
                    ready_rx.await?;
                    Some((start, checkout_rx, profile_turn))
                } else {
                    None
                };
                let mut logout = std::pin::pin!(LOGOUT_CHECKOUT_BARRIER.scope(
                    (Cell::new(Some(checkout)), barrier.clone()),
                    owner.logout_command(admitted, 1),
                ));
                tokio::select! {
                    () = barrier.0.notified() => {}
                    reply = &mut logout => return Err(format!("logout ended before {stage}: {reply:?}").into()),
                }
                h.root.await_ready().await?;
                if stage == "inventory_capacity_holder" {
                    // Block only the capacity read's PostgreSQL statement after
                    // it takes the single holder. Release the lock promptly once
                    // the logout attempts its gameplay-fence checkout.
                    let mut lock = h.pool.begin().await?;
                    sqlx::query("LOCK TABLE game_character_roots IN ACCESS EXCLUSIVE MODE")
                        .execute(&mut *lock).await?;
                    let weights = crate::gameplay_transport::item_ref_admission::NativeItemWeights(
                        active.native_gameplay().ok_or("native item weights")?,
                    ).with_wheel(owner.premium_coordinator);
                    let mut capacity = std::pin::pin!(h.root.read_inventory_capacity(
                        &authority, &h.node, admitted.item_fence.ok_or("current item fence")?, None, &weights,
                    ));
                    assert!(poll_fn(|cx| Poll::Ready(capacity.as_mut().poll(cx))).await.is_pending());
                    assert!(matches!(h.root.try_issue_semantic_pass(), Err(crate::durability::DurabilityError::RootUnavailable)));
                    barrier.1.notify_one();
                    assert!(poll_fn(|cx| Poll::Ready(logout.as_mut().poll(cx))).await.is_pending());
                    lock.rollback().await?;
                    assert!(capacity.await?.is_some(), "the capacity reader must own a real observation");
                    return TestResult::Ok(logout.await);
                }
                if stage == "offline_training_revision" {
                    // The first read has returned; only the old combined
                    // budget should age before the second checkout starts.
                    tokio::time::pause();
                    tokio::time::advance(crate::durability::ROOT_RECOVERY_WINDOW).await;
                    tokio::time::resume();
                }
                let held = if let Some((start, checkout, profile_turn)) = profile_checkout {
                    start.send(()).map_err(|_| "monster profile turn ended early")?;
                    let held = checkout.await??;
                    profile_turn.await?;
                    held
                } else {
                    h.root.try_issue_semantic_pass()?
                };
                barrier.1.notify_one();
                assert!(poll_fn(|cx| Poll::Ready(logout.as_mut().poll(cx))).await.is_pending());
                held.run(|_, _| Box::pin(async { Ok(()) })).await?;
                TestResult::Ok(logout.await)
            })
            .await??;
            assert_eq!(
                reply,
                LogoutReply::Result(LogoutResult::Accepted),
                "the first logout must release after {stage} contention clears"
            );
            assert_eq!(
                store.current_session(session).await?.session_state(),
                GameSessionState::Terminal,
            );
            if stage.starts_with("familiar") {
                assert_eq!(
                    receipt_count_for(&h, None).await?,
                    1,
                    "familiar clean end commits once"
                );
            }
            if stage.starts_with("offline_training") {
                let markers: i64 = sqlx::query_scalar(
                    "SELECT count(*) FROM game_character_training_markers \
                     WHERE game_session_id=encode($1,'hex')::uuid AND cause='logout'",
                )
                .bind(session.as_bytes().as_slice())
                .fetch_one(&h.pool)
                .await?;
                assert_eq!(markers, 1, "logout commits its training marker once");
            }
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
                h.root.await_ready().await?;
                let held = h.root.try_issue_semantic_pass()?;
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

        // This is the real logout producer and its minted transition, with no
        // physical familiar. Hide only a real commit acknowledgement, or hold
        // the real root precisely after retention and before the write attempt.
        let (first, writes) = owner
            .test_familiar_clean_end_probe(owner.logout_session(admitted), Some(committed))
            .await;
        assert_eq!(first, LogoutReply::Result(LogoutResult::Busy));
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
        let held = h.root.try_issue_semantic_pass()?;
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
        let (other, writes) = owner
            .test_familiar_clean_end_probe(
                owner.save_familiar_logout(
                    actor,
                    session,
                    FamiliarActorEnd::Logout(
                        transport,
                        attempt.checked_add(1).ok_or("attempt overflow")?,
                    ),
                ),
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
                Finish::Logout | Finish::Loss | Finish::TrainingRefused | Finish::HolderBusy(_) | Finish::TrainingHolderBusy => {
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
            Finish::Logout => {
                let (reply, writes) = owner
                    .test_familiar_clean_end_probe(owner.logout_session(admitted), None)
                    .await;
                assert_eq!(reply, LogoutReply::Result(LogoutResult::Accepted));
                assert_eq!(writes, if committed { 0 } else { 1 });
            }
            Finish::HolderBusy(_) => {
                return Err("holder case already finished".into());
            }
            Finish::TrainingHolderBusy => {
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
                    .test_familiar_clean_end_probe(owner.logout_session(unbound), None)
                    .await;
                assert_eq!(reply, LogoutReply::Result(LogoutResult::Busy));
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
                // The precommit refusal must not retain a committing kill mark
                // for this still-active principal or replay its familiar write.
                let (reply, writes) = owner
                    .test_familiar_clean_end_probe(owner.logout_session(admitted), None)
                    .await;
                assert_eq!(reply, LogoutReply::Result(LogoutResult::Accepted));
                assert_eq!(writes, 0);
            }
            Finish::Loss => {
                let (loss, writes) = owner
                    .test_familiar_clean_end_probe(
                        owner.lose_control(admitted, Duration::ZERO, None),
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
                        owner.release_after_grace(admitted),
                        Some(true),
                    ),
                )
                .await?;
                assert_eq!(released, GraceExpiryResult::Released);
                assert_eq!(writes, if committed { 0 } else { 1 });
            }
            Finish::Terminal | Finish::RetiredOwner => return Err("not a release case".into()),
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
