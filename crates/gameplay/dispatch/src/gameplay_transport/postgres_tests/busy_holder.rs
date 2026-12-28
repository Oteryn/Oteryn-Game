//! NODEBOOT-1: admission entry steps and command gating reads wait for a busy durability
//! holder instead of refusing at once.
use super::fixture::{Harness, debug, run};
use super::house_transfer_fixtures::hold_holder;
use super::{
    Dependencies, TestResult, initialize_positioned_actor_with_lease, prepare_current_session, track,
};
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::foundation::AuthenticatedTransportRefV1;
use crate::gameplay_transport::AdmissionRetryBudget;
use crate::gameplay_transport::connection::FirstEntryOutcome;
use crate::gameplay_transport::connection::FreshAdmissionAuthority;
use std::time::Duration;

#[test]
fn a_committed_actor_enters_after_a_busy_holder_is_returned_postgres() -> TestResult {
    committed_actor_enters_after_busy_holder(false, 0)
}

#[test]
fn g17_first_entry_uses_the_final_partial_holder_window_postgres() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    committed_actor_enters_after_busy_holder(true, 0)
}

#[test]
fn a_committed_actor_enters_with_its_reads_on_read_connections_postgres() -> TestResult {
    committed_actor_enters_after_busy_holder(false, 2)
}

fn committed_actor_enters_after_busy_holder(
    final_window: bool,
    read_connections: u32,
) -> TestResult {
    super::kill_reward_e2e_fixtures::scenario_thread::run("first-entry-busy-holder", move || {
        run(async move |admin| {
            let mut h =
                Harness::create_with_admission_seed(admin, "first_entry_busy_holder", false, false)
                    .await?;
            h.root = h.root.clone().with_test_read_connections(read_connections);
            let request = prepare_current_session(&h).await?;
            let seal = h.recovery.seal_current().map_err(debug)?;
            let authority = h
                .root
                .open_character_authority(&seal)
                .await
                .map_err(debug)?;
            let dependencies = Dependencies::new()?;
            let owner = dependencies.owner(&h, &authority);
            let session = dependencies.admitted.game_session_id;
            // One background pass holds the holder past the whole blind retry span the first
            // entry used to have (RECONCILE_ATTEMPTS rounds of RECONCILE_BACKOFF).
            let mut budget = AdmissionRetryBudget::for_root(&session, &h.root);
            let hold = if final_window {
                // A whole retry interval would overshoot the deadline.
                budget.backoff = Duration::from_secs(1);
                budget.deadline = tokio::time::Instant::now() + Duration::from_millis(800);
                Duration::from_millis(100)
            } else {
                Duration::from_millis(1_500)
            };
            let busy = hold_holder(&h.root, hold)?;
            let entry = Box::pin(owner.enter_committed_actor(
                &budget,
                &request,
                session,
                AuthenticatedTransportRefV1::decode(&[9; 16]).map_err(debug)?,
                dependencies.actor,
            ));
            let (outcome, item_fence, _) = if final_window {
                crate::durability::with_holder_deadline(budget.deadline, entry).await
            } else {
                entry.await
            };
            busy.await??;
            assert!(
                matches!(
                    outcome,
                    FirstEntryOutcome::Positioned | FirstEntryOutcome::Reconciled
                ),
                "{outcome:?}"
            );
            assert!(item_fence.is_some());
            drop(owner);
            drop(seal);
            h.cleanup().await
        })
    })
}

#[test]
fn fresh_cast_facts_need_only_one_holder_pass_postgres() -> TestResult {
    super::kill_reward_e2e_fixtures::scenario_thread::run("cast-facts-holder", || {
        run(async |admin| {
            use crate::domain::CharacterId;
            use crate::durability::DurabilityRoot;
            use crate::gameplay_transport::{CastFactsLoad, load_character_cast_facts};
            use std::future::{Future, poll_fn};
            use std::task::Poll;

            let h = crate::bestiary_postgres_harness::Harness::create_with_bootstrap_vocation(
                admin, "cast_facts_holder", "Druid",
            ).await?;
            let seal = h.recovery.seal_current().map_err(debug)?;
            let authority = h.root.open_character_authority(&seal).await.map_err(debug)?;
            let character = CharacterId::from_bytes(super::fixture::id(41)).map_err(debug)?;
            {
                let mut read = std::pin::pin!(DurabilityRoot::with_holder_owner(
                    load_character_cast_facts(&h.root, &authority, character)
                ));
                let first = poll_fn(|cx| Poll::Ready(read.as_mut().poll(cx))).await;
                assert!(first.is_pending() && !h.root.is_ready());

                // Reserve the next checkout after the cast-facts read has taken
                // its first holder. Another owner must not split its snapshot.
                let loaded = crate::gameplay_transport::with_next_checkout_taken(
                    &h.root, std::future::ready(()), read,
                ).await;
                assert!(matches!(loaded, CastFactsLoad::Ready { facts, character_revision }
                    if character_revision.get() == 1
                        && facts.vocation == crate::spell::Vocation::Druid
                        && facts.level == 1), "{loaded:?}");
            }
            drop(authority);
            drop(seal);
            h.cleanup().await
        })
    })
}

#[test]
fn fresh_promotion_snapshot_needs_only_one_holder_pass_postgres() -> TestResult {
    use crate::durability::DurabilityRoot;
    use crate::gameplay_transport::promotion_login::PromotionSnapshot;
    use std::future::{Future, poll_fn};
    use std::task::Poll;

    super::kill_reward_e2e_fixtures::scenario_thread::run("promotion-login-holder", || {
        run(async |admin| {
            let h = Harness::create_with_admission_seed(admin, "promotion_login_holder", true, false).await?;
            prepare_current_session(&h).await?;
            let seal = h.recovery.seal_current().map_err(debug)?;
            let authority = h.root.open_character_authority(&seal).await.map_err(debug)?;
            let dependencies = Dependencies::new()?;
            let owner = dependencies.owner(&h, &authority);
            let session = dependencies.admitted.game_session_id;
            let fence = owner
                .current_quest_fence_durable(session).await?
                .ok_or("active admission fence")?.item_fence();
            {
                let mut reading = std::pin::pin!(DurabilityRoot::with_holder_owner(
                    owner.admit_promotion(session, Some(fence))
                ));
                let first = poll_fn(|cx| Poll::Ready(reading.as_mut().poll(cx))).await;
                assert!(first.is_pending() && !h.root.is_ready());

                // Reserve the next pass for a different owner while login reads its snapshot.
                crate::gameplay_transport::with_next_checkout_taken(
                    &h.root, std::future::ready(()), reading,
                ).await.map_err(debug)?;
                assert_eq!(
                    owner.states.premium_sessions.lock().map_err(debug)?.promotion_snapshot(session),
                    PromotionSnapshot::Known(false),
                );
            }
            drop(owner);
            drop(authority);
            drop(seal);
            h.cleanup().await
        })
    })
}

#[test]
fn logout_pvp_holder_exhaustion_keeps_the_session_retryable_postgres() -> TestResult {
    super::kill_reward_e2e_fixtures::scenario_thread::run("logout-pvp-holder", || {
        run(async |admin| {
            use crate::foundation::GameSessionState;
            use crate::gameplay_transport::connection::LogoutReply;
            use oteryn_protocol_oteryn::logout::LogoutResult;

            let h = Harness::create_with_admission_seed(admin, "logout_pvp_holder", true, false)
                .await?;
            prepare_current_session(&h).await?;
            let seal = h.recovery.seal_current().map_err(debug)?;
            let authority = h.root.open_character_authority(&seal).await.map_err(debug)?;
            let dependencies = Dependencies::new()?;
            let owner = dependencies.owner(&h, &authority);
            initialize_positioned_actor_with_lease(&owner, &dependencies).await?;
            track(&owner, &dependencies)?;
            dependencies.bind_current_lease(&owner).await?;

            let held = crate::gameplay_transport::fixture_checkout(h.root.checkout_background_semantic_pass())?;
            {
                let mut logout = std::pin::pin!(owner.logout(dependencies.admitted));
                let pending = std::future::poll_fn(|context| {
                    std::task::Poll::Ready(std::future::Future::poll(logout.as_mut(), context))
                }).await;
                assert!(pending.is_pending(), "logout must retry a busy checkout");
                assert_eq!(
                    tokio::time::timeout(crate::durability::DB_PASS_DEADLINE, logout).await?,
                    LogoutReply::Result(LogoutResult::Busy),
                    "a checkout miss must leave the current transport usable"
                );
            }
            drop(held);
            h.root.await_ready().await?;
            let store = FreshAdmissionStore::from_root(h.root.clone());
            let session = dependencies.admitted.game_session_id;
            assert_eq!(store.current_session(session).await?.session_state(), GameSessionState::Active);
            assert!(priority_handoff(&h.root, async {
                owner.logout(dependencies.admitted).await == LogoutReply::Result(LogoutResult::Accepted)
            }).await?);
            assert_eq!(store.current_session(session).await?.session_state(), GameSessionState::Terminal);
            eprintln!("LOGOUT_PVP_HOLDER bounded retry, active after BUSY, terminal after handoff");
            drop(owner);
            drop(seal);
            h.cleanup().await
        })
    })
}

#[test]
fn trade_open_retains_foreground_demand_until_its_name_reads_complete_postgres() -> TestResult {
    super::kill_reward_e2e_fixtures::scenario_thread::run("trade-open-busy-holder", || {
        run(async |admin| {
            let h =
                Harness::create_with_admission_seed(admin, "trade_open_busy_holder", true, false)
                    .await?;
            prepare_current_session(&h).await?;
            let seal = h.recovery.seal_current().map_err(debug)?;
            let authority = h
                .root
                .open_character_authority(&seal)
                .await
                .map_err(debug)?;
            let dependencies = Dependencies::new()?;
            let owner = dependencies.owner(&h, &authority);
            dependencies.initialize(&owner).await;
            owner
                .runtime
                .lock()
                .await
                .initialize_first_entry_position(dependencies.actor)
                .map_err(debug)?;
            let held = crate::gameplay_transport::fixture_checkout(h.root.checkout_background_semantic_pass()).map_err(debug)?;
            {
                let opening = crate::durability::DurabilityRoot::with_holder_owner(
                    owner.trade_open(dependencies.admitted),
                );
                let mut opening = std::pin::pin!(opening);
                let first = std::future::poll_fn(|cx| {
                    std::task::Poll::Ready(std::future::Future::poll(opening.as_mut(), cx))
                })
                .await;
                assert!(
                    first.is_pending(),
                    "trade open must wait for the busy holder"
                );
                held.run(|_, _| Box::pin(async { Ok(()) })).await?;
                // Reproduce the scheduler retaking the holder before the waiting name
                // reader is polled again. Its FIFO ticket alone does not stop background passes.
                for _ in 0..16 {
                    assert!(matches!(
                        crate::gameplay_transport::fixture_checkout(h.root.checkout_background_semantic_pass()),
                        Err(crate::durability::DurabilityError::RootNotReady)
                    ));
                }
                assert_eq!(opening.await, Some(()));
            }
            // A completed admission must release its preference for ordinary scheduled work.
            crate::gameplay_transport::fixture_checkout(h.root.checkout_background_semantic_pass())?
                .run(|_, _| Box::pin(async { Ok(()) }))
                .await?;
            drop(owner);
            drop(seal);
            h.cleanup().await
        })
    })
}

#[test]
fn trade_join_uses_retained_name_when_holder_is_busy_postgres() -> TestResult {
    use crate::gameplay_transport::connection::join_recovery::{
        JOIN_RECOVERY, JoinRecovery, retain_join_name,
    };
    use oteryn_protocol_oteryn::entity_names::EntityDisplayName;

    super::kill_reward_e2e_fixtures::scenario_thread::run("trade-join-retained-name", || {
        run(async |admin| {
            let h = Harness::create_with_admission_seed(admin, "trade_join_name", true, false).await?;
            prepare_current_session(&h).await?;
            let seal = h.recovery.seal_current().map_err(debug)?;
            let authority = h.root.open_character_authority(&seal).await.map_err(debug)?;
            let dependencies = Dependencies::new()?;
            let owner = dependencies.owner(&h, &authority);
            dependencies.initialize(&owner).await;
            owner.runtime.lock().await.initialize_first_entry_position(dependencies.actor).map_err(debug)?;
            let admitted = dependencies.admitted;
            let (name, _, _) = owner.chat_speaker_name(admitted.game_session_id).await.ok_or("durable join name")?;
            let name = EntityDisplayName::new(&name).map_err(debug)?;
            let held = crate::gameplay_transport::fixture_checkout(h.root.checkout_background_semantic_pass())?;
            let deadline = tokio::time::Instant::now();
            JOIN_RECOVERY.scope(JoinRecovery::by(deadline), async {
                retain_join_name(dependencies.actor, name);
                assert_eq!(
                    crate::durability::with_holder_deadline(deadline, owner.trade_open(admitted)).await,
                    Some(()),
                    "trade preparation can use the same verified name as the join snapshot"
                );
            }).await;
            held.run(|_, _| Box::pin(async { Ok(()) })).await?;
            drop(owner);
            drop(seal);
            h.cleanup().await
        })
    })
}

#[test]
fn busy_cyclopedia_tracker_rejects_missing_or_replaced_item_fence_postgres() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    super::kill_reward_e2e_fixtures::scenario_thread::run("tracker-busy-keeps-required-fence", move || {
        crate::bestiary_postgres_harness::runtime()?.block_on(async move {
            let h = Harness::create_with_admission_seed(admin, "tracker_required_fence", true, false).await?;
            prepare_current_session(&h).await?;
            let seal = h.recovery.seal_current().map_err(debug)?;
            let authority = h.root.open_character_authority(&seal).await.map_err(debug)?;
            let deps = Dependencies::new()?;
            let owner = deps.owner(&h, &authority);
            let mut admitted = deps.admitted;
            admitted.item_fence = None;
            let mut held = crate::gameplay_transport::fixture_checkout(h.root.checkout_ready())?;
            assert_eq!(owner.cyclopedia_tracker_join(admitted).await, Err(()));
            let store = FreshAdmissionStore::from_root(h.root.clone());
            assert_eq!(held.return_to_pool_observed_until(
                std::time::Instant::now() + crate::durability::DB_PASS_DEADLINE
            ).await, sqlx::pool::PoolConnectionReturnDisposition::ReturnedToIdle);
            let current = crate::gameplay_transport::item_fence_of(
                store.current_session(admitted.game_session_id).await?,
            ).ok_or("current item fence")?;
            admitted.item_fence = Some(crate::durability::item_transfer::CurrentCharacterItemFence {
                character_lease_generation: current.character_lease_generation.checked_add(1).ok_or("lease overflow")?,
                ..current
            });
            assert_eq!(owner.cyclopedia_tracker_join(admitted).await, Err(()));
            admitted.item_fence = Some(current);
            assert!(owner.cyclopedia_tracker_join(admitted).await.map_err(|()| "valid tracker fence")?.is_some());
            drop(owner);
            drop(authority);
            drop(seal);
            h.cleanup().await
        })
    })
}

#[test]
fn tracker_join_waits_for_the_holder_after_validating_its_fence_postgres() -> TestResult {
    super::kill_reward_e2e_fixtures::scenario_thread::run("tracker-join-held-read", || {
        run(async |admin| {
            use crate::gameplay_transport::cyclopedia_tracker::TRACKER_JOIN_READ_BARRIER;
            use std::sync::Arc;
            use tokio::sync::Notify;
            let h =
                Harness::create_with_admission_seed(admin, "tracker_join_held_read", true, false)
                    .await?;
            prepare_current_session(&h).await?;
            let seal = h.recovery.seal_current().map_err(debug)?;
            let authority = h
                .root
                .open_character_authority(&seal)
                .await
                .map_err(debug)?;
            let deps = Dependencies::new()?;
            let owner = deps.owner(&h, &authority);
            let mut admitted = deps.admitted;
            admitted.item_fence = crate::gameplay_transport::item_fence_of(
                FreshAdmissionStore::from_root(h.root.clone())
                    .current_session(admitted.game_session_id)
                    .await?,
            );
            {
                let barrier = Arc::new((Notify::new(), Notify::new()));
                let mut join = std::pin::pin!(
                    TRACKER_JOIN_READ_BARRIER
                        .scope(barrier.clone(), owner.cyclopedia_tracker_join(admitted),)
                );
                tokio::select! {
                    () = barrier.0.notified() => {}
                    result = join.as_mut() => return Err(format!("tracker join ended before fence check: {result:?}").into()),
                }
                let mut held = crate::gameplay_transport::fixture_checkout(h.root.checkout_ready())?;
                barrier.1.notify_one();
                assert!(
                    poll_pending(join.as_mut()).await,
                    "tracker data is required in the join snapshot"
                );
                return_holder(&mut held).await;
                assert!(join.await.map_err(|()| "valid tracker fence")?.is_some());
            }
            drop(owner);
            drop(authority);
            drop(seal);
            h.cleanup().await
        })
    })
}

#[test]
fn chat_open_retries_a_busy_holder_before_admitting_the_speaker_postgres() -> TestResult {
    super::kill_reward_e2e_fixtures::scenario_thread::run("chat-open-held-read", || {
        run(async |admin| {
            let h = Harness::create_with_admission_seed(admin, "chat_open_held_read", true, false)
                .await?;
            prepare_current_session(&h).await?;
            let seal = h.recovery.seal_current().map_err(debug)?;
            let authority = h
                .root
                .open_character_authority(&seal)
                .await
                .map_err(debug)?;
            let deps = Dependencies::new()?;
            let owner = deps.owner(&h, &authority);
            let session = deps.admitted.game_session_id;
            let mut held = crate::gameplay_transport::fixture_checkout(h.root.checkout_ready())?;
            {
                let mut opening = std::pin::pin!(owner.chat_open(session));
                assert!(
                    poll_pending(opening.as_mut()).await,
                    "chat must wait for its speaker"
                );
                return_holder(&mut held).await;
                opening.await;
            }
            assert!(owner.states.chat.speaker_name(session).is_some());
            drop(owner);
            drop(authority);
            drop(seal);
            h.cleanup().await
        })
    })
}

async fn poll_pending(mut future: std::pin::Pin<&mut impl std::future::Future>) -> bool {
    std::future::poll_fn(|cx| std::task::Poll::Ready(future.as_mut().poll(cx).is_pending())).await
}

async fn return_holder(held: &mut sqlx::pool::PoolConnection<sqlx::Postgres>) {
    assert_eq!(
        held.return_to_pool_observed_until(
            std::time::Instant::now() + crate::durability::DB_PASS_DEADLINE
        )
        .await,
        sqlx::pool::PoolConnectionReturnDisposition::ReturnedToIdle,
    );
}

/// Every step refreshes the session's PvP locks from durable state first; a step that met a
/// background pass on the holder was rejected (the node-boot use-wire `step_blocked` stage).
#[test]
fn a_step_lock_refresh_waits_for_a_busy_holder_postgres() -> TestResult {
    super::kill_reward_e2e_fixtures::scenario_thread::run("pvp-refresh-busy-holder", || {
        run(async |admin| {
            let h =
                Harness::create_with_admission_seed(admin, "pvp_refresh_busy_holder", true, false)
                    .await?;
            prepare_current_session(&h).await?;
            let seal = h.recovery.seal_current().map_err(debug)?;
            let authority = h
                .root
                .open_character_authority(&seal)
                .await
                .map_err(debug)?;
            let dependencies = Dependencies::new()?;
            let owner = dependencies.owner(&h, &authority);
            initialize_positioned_actor_with_lease(&owner, &dependencies).await?;
            track(&owner, &dependencies)?;
            dependencies.bind_current_lease(&owner).await?;
            let session = dependencies.admitted.game_session_id;
            assert!(owner.refresh_pvp_locks(dependencies.actor, session).await);
            let busy = hold_holder(&h.root, Duration::from_millis(300))?;
            let refreshed = owner.refresh_pvp_locks(dependencies.actor, session).await;
            busy.await??;
            assert!(refreshed, "the timed refresh refused on a busy holder");
            let refreshed = priority_handoff(
                &h.root,
                owner.refresh_pvp_locks(dependencies.actor, session),
            )
            .await?;
            assert!(refreshed, "the refresh refused on a busy holder");
            drop(owner);
            drop(seal);
            h.cleanup().await
        })
    })
}

#[test]
fn activity_input_waits_for_a_busy_holder_postgres() -> TestResult {
    super::kill_reward_e2e_fixtures::scenario_thread::run("activity-input-busy-holder", || {
        run(async |admin| {
            let h = Harness::create_with_admission_seed(
                admin,
                "activity_input_busy_holder",
                true,
                false,
            )
            .await?;
            prepare_current_session(&h).await?;
            let seal = h.recovery.seal_current().map_err(debug)?;
            let authority = h
                .root
                .open_character_authority(&seal)
                .await
                .map_err(debug)?;
            let dependencies = Dependencies::new()?;
            let owner = dependencies.owner(&h, &authority);
            let mut admitted = dependencies.admitted;
            admitted.item_fence = crate::gameplay_transport::item_fence_of(
                FreshAdmissionStore::from_root(h.root.clone())
                    .current_session_at(admitted.game_session_id)
                    .await?
                    .0,
            );
            admitted.continuity.selected_capabilities =
                crate::gameplay_transport::capabilities::SelectedCapabilities::select(
                    &[crate::gameplay_transport::capabilities::OfferedCapability {
                        id: oteryn_protocol_oteryn::boss_encounter::CAPABILITY_BOSS_ENCOUNTER_V1,
                        requires: &[],
                    }],
                    &[oteryn_protocol_oteryn::boss_encounter::CAPABILITY_BOSS_ENCOUNTER_V1],
                )
                .ok_or("activity capability")?;
            assert!(owner.activity_transfer_input(admitted).await.is_ok());
            let busy = hold_holder(&h.root, Duration::from_millis(300))?;
            let accepted = owner.activity_transfer_input(admitted).await;
            busy.await??;
            assert!(
                accepted.is_ok(),
                "the timed activity input refused on a busy holder"
            );
            let accepted = priority_handoff(&h.root, async {
                owner.activity_transfer_input(admitted).await.is_ok()
            })
            .await?;
            assert!(
                accepted,
                "a background pass must not close ordinary activity-capable input"
            );
            // A persistently unavailable root still authorizes no input.
            let held = crate::gameplay_transport::fixture_checkout(h.root.checkout_semantic_pass())?;
            assert!(matches!(
                owner.activity_transfer_input(admitted).await,
                Err(crate::durability::DurabilityError::RootNotReady)
            ));
            held.run(|_, _| Box::pin(async { Ok(()) })).await?;
            drop(owner);
            drop(seal);
            h.cleanup().await
        })
    })
}

// The caller is the real fenced read/input guard. Keep its holder identity independent
// from the fixture returning the pass, then reproduce immediate scheduler reacquisition.
async fn priority_handoff(
    root: &crate::durability::DurabilityRoot,
    operation: impl std::future::Future<Output = bool>,
) -> TestResult<bool> {
    use std::{future::Future, task::Poll};
    let held = crate::gameplay_transport::fixture_checkout(root.checkout_background_semantic_pass()).map_err(debug)?;
    let operation = crate::durability::DurabilityRoot::with_holder_owner(operation);
    let mut operation = std::pin::pin!(operation);
    let first = std::future::poll_fn(|cx| Poll::Ready(operation.as_mut().poll(cx))).await;
    assert!(first.is_pending(), "a busy guard must await the holder");
    held.run(|_, _| Box::pin(async { Ok(()) })).await?;
    for _ in 0..16 {
        assert!(matches!(
            crate::gameplay_transport::fixture_checkout(root.checkout_background_semantic_pass()),
            Err(crate::durability::DurabilityError::RootNotReady)
        ));
    }
    let result = operation.await;
    crate::gameplay_transport::fixture_checkout(root.checkout_background_semantic_pass())?
        .run(|_, _| Box::pin(async { Ok(()) }))
        .await?;
    Ok(result)
}

/// Platform numbers its answers, so the accepted revision tells how often it was asked. The
/// fixture gives revision 2 to the first question.
#[test]
fn a_busy_holder_does_not_ask_platform_for_the_account_again_postgres() -> TestResult {
    const ACCOUNT: &str = "01934f10-7c01-7001-805b-3b1122334401";
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        eprintln!("BUSY_ACCEPT POSTGRES_CASE_SKIPPED: no admin URL");
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("busy-evidence-accept", || {
        run(async |admin| {
            let h = Harness::create_with_admission_seed(admin, "busy_evidence_accept", true, false)
                .await?;
            let source = super::house_transfer_fixtures::RecoverySource::start(&h).await?;
            let held = hold_holder(&h.root, Duration::from_millis(600))?;
            let started = tokio::time::Instant::now();
            source
                .evidence
                .refresh_account_until(&h.root, &h.node, ACCOUNT, started + Duration::from_secs(5))
                .await
                .map_err(debug)?;
            assert!(
                started.elapsed() >= Duration::from_millis(500),
                "the acceptance must have met the busy holder"
            );
            held.await??;
            let revisions: Vec<String> = sqlx::query_scalar(
                "SELECT source_revision::text FROM game_durability_native_source_floors \
                 WHERE operation='ReadAccountSecurityV1'",
            )
            .fetch_all(&h.pool)
            .await?;
            assert_eq!(revisions, ["2"], "one question to Platform");
            drop(source);
            h.cleanup().await
        })
    })
}

#[test]
fn chat_speaker_join_observes_current_identity_in_one_holder_postgres() -> TestResult {
    use super::fixture::id;
    use crate::durability::DurabilityRoot;
    use std::future::{Future, poll_fn};
    use std::task::Poll;

    super::kill_reward_e2e_fixtures::scenario_thread::run("join-chat-identity", || {
        run(async |admin| {
            let h = Harness::create_with_admission_seed(admin, "joined_chat_identity", true, false).await?;
            prepare_current_session(&h).await?;
            let seal = h.recovery.seal_current().map_err(debug)?;
            let authority = h.root.open_character_authority(&seal).await.map_err(debug)?;
            let deps = Dependencies::new()?;
            let owner = deps.owner(&h, &authority);
            deps.initialize(&owner).await;
            let session = deps.admitted.game_session_id;
            let read = || owner.chat_speaker_name(session);
            let expected = read().await.ok_or("baseline durable speaker")?;
            let (name, level): (String, i64) = sqlx::query_as(
                "SELECT r.name, p.level FROM game_character_roots r
                 JOIN game_character_progression_state p USING (character_id)
                 WHERE r.character_id = encode($1,'hex')::uuid",
            ).bind(id(41).as_slice()).fetch_one(&h.pool).await?;
            assert_eq!(expected, (name, id(41), u32::try_from(level)?));
            {
                let mut reading = std::pin::pin!(DurabilityRoot::with_holder_owner(read()));
                let first = poll_fn(|cx| Poll::Ready(reading.as_mut().poll(cx))).await;
                assert!(first.is_pending() && !h.root.is_ready());
                let read = crate::gameplay_transport::with_next_checkout_taken(
                    &h.root, std::future::ready(()), reading,
                ).await;
                assert_eq!(read, Some(expected));
            }
            drop(owner);
            drop(authority);
            drop(seal);
            h.cleanup().await
        })
    })
}

#[test]
fn achievement_page_waits_for_busy_holder_postgres() -> TestResult {
    use crate::achievement_catalogue::AccountAchievementsRequest;
    use crate::gameplay_transport::connection::AccountAchievementsReply;
    use oteryn_protocol_oteryn::account_achievements::{
        AchievementCompletion, decode_account_achievements_result,
    };
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("achievement-page-handoff", || {
        run(async |admin| {
            let h =
                Harness::create_with_admission_seed(admin, "achievement_page_handoff", true, false)
                    .await?;
            prepare_current_session(&h).await?;
            let seal = h.recovery.seal_current().map_err(debug)?;
            let authority = h
                .root
                .open_character_authority(&seal)
                .await
                .map_err(debug)?;
            let deps = Dependencies::new()?;
            let owner = deps.owner(&h, &authority);
            let request = AccountAchievementsRequest {
                account_id: super::fixture::id(40),
                page: 0,
                completion: AchievementCompletion::Completed,
                game_session_id: *deps.admitted.game_session_id.as_bytes(),
                command_id: deps.admitted.continuity.next_command_id,
            };
            assert!(priority_handoff(&h.root, async {
                matches!(owner.account_achievements(request).await, AccountAchievementsReply::Page(bytes)
                    if decode_account_achievements_result(&bytes).is_ok_and(|page| page.page == 0))
            }).await?);
            drop(owner);
            drop(authority);
            drop(seal);
            h.cleanup().await
        })
    })
}

#[test]
fn quest_callback_resume_waits_for_the_grizzly_lookup_postgres() -> TestResult {
    super::kill_reward_e2e_fixtures::scenario_thread::run("quest-callback-busy-holder", || {
        run(async |admin| {
            let h = Harness::create_with_admission_seed(
                admin,
                "quest_callback_busy_holder",
                true,
                false,
            )
            .await?;
            println!("POSTGRES_STARTED quest_callback_busy_holder");
            prepare_current_session(&h).await?;
            let seal = h.recovery.seal_current().map_err(debug)?;
            let authority = h
                .root
                .open_character_authority(&seal)
                .await
                .map_err(debug)?;
            let dependencies = Dependencies::new()?;
            let owner = dependencies.owner(&h, &authority);
            let mut admitted = dependencies.admitted;
            let busy = hold_holder(&h.root, Duration::from_millis(1_250))?;

            let playable = owner.prepare_quest_callback_resume(&mut admitted).await;

            busy.await??;
            assert!(
                playable,
                "a returning holder must allow the first Grizzly visit lookup"
            );
            drop(owner);
            drop(seal);
            println!("POSTGRES_COMPLETED quest_callback_busy_holder");
            h.cleanup().await
        })
    })
}

/// An operation that shares its owner with an older one starts behind the older one's ticket.
/// When that one ends first, the operation takes a ticket itself instead of being refused.
#[test]
fn a_budget_takes_its_own_ticket_after_the_owners_first_one_ends_postgres() -> TestResult {
    super::kill_reward_e2e_fixtures::scenario_thread::run("budget-own-holder-ticket", || {
        run(async |admin| {
            let h = Harness::create_with_admission_seed(admin, "budget_own_ticket", false, false)
                .await?;
            println!("POSTGRES_STARTED budget_own_ticket");
            let session = Dependencies::new()?.admitted.game_session_id;
            crate::durability::DurabilityRoot::with_holder_owner(async {
                let busy = hold_holder(&h.root, Duration::from_millis(1_000))?;
                let budget = AdmissionRetryBudget::for_root(&session, &h.root);
                let older = h.root.holder_waiter().ok_or("the owner's first ticket")?;
                assert!(budget.retries_holder_until_deadline().await);
                drop(older);
                assert!(
                    budget.retries_holder_until_deadline().await,
                    "the remaining operation of the owner must keep waiting"
                );
                assert!(h.root.has_holder_waiter());
                drop(budget);
                busy.await??;
                // While the older operation keeps the ticket, the wait still ends with the
                // budget of this one.
                let busy = hold_holder(&h.root, Duration::from_millis(1_500))?;
                let mut budget = AdmissionRetryBudget::for_root(&session, &h.root);
                budget.deadline = tokio::time::Instant::now() + Duration::from_millis(600);
                let older = h.root.holder_waiter().ok_or("the owner's ticket")?;
                let mut waits = 0;
                while budget.retries_holder_until_deadline().await {
                    waits += 1;
                }
                assert!(waits > 0);
                assert!(tokio::time::Instant::now() >= budget.deadline);
                assert!(
                    !busy.is_finished(),
                    "the budget must end before the busy holder"
                );
                drop(older);
                busy.await??;
                Ok::<_, Box<dyn std::error::Error>>(())
            })
            .await?;
            println!("POSTGRES_COMPLETED budget_own_ticket");
            h.cleanup().await
        })
    })
}

#[test]
fn ground_projection_waits_for_a_busy_holder_postgres() -> TestResult {
    super::kill_reward_e2e_fixtures::scenario_thread::run("ground-projection-busy-holder", || {
        run(async |admin| {
            let h =
                Harness::create_with_admission_seed(admin, "ground_projection_busy", true, false)
                    .await?;
            println!("POSTGRES_STARTED ground_projection_busy");
            let fence = super::fixture::fence(1)?;
            let busy = |error: &crate::durability::DurabilityError| {
                crate::gameplay_transport::checkout_outcome(error)
            };
            let read = crate::gameplay_transport::loop_move::foreground_projection_read(
                &h.root,
                || h.root.read_item_loop_ground_for_scope(fence.runtime_scope),
                busy,
            );
            assert!(priority_handoff(&h.root, async { read.await.is_some() }).await?);
            let attempts = std::cell::Cell::new(0);
            let rejected = crate::gameplay_transport::loop_move::projection_read(
                || {
                    attempts.set(attempts.get() + 1);
                    std::future::ready(Err::<(), _>(
                        crate::durability::DurabilityError::CommitRejected,
                    ))
                },
                busy,
            )
            .await;
            assert!(rejected.is_none());
            assert_eq!(attempts.get(), 1);
            println!("POSTGRES_COMPLETED ground_projection_busy");
            h.cleanup().await
        })
    })
}

/// The turn of a background pass ends a fixed time after its first read, and a waiting foreground
/// owner then goes first. The view read after that has to be answered all the same, not refused
/// until its own deadline.
#[test]
fn view_read_outlives_a_spent_background_turn_postgres() -> TestResult {
    super::kill_reward_e2e_fixtures::scenario_thread::run("view-spent-background-turn", || {
        run(async |admin| {
            let h = Harness::create_with_admission_seed(admin, "view_spent_turn", true, false)
                .await?;
            let scope = super::fixture::fence(1)?.runtime_scope;
            let busy = |error: &crate::durability::DurabilityError| {
                crate::gameplay_transport::checkout_outcome(error)
            };
            let pass = h.root.with_background_operation(async {
                h.root.read_item_loop_ground_for_scope(scope).await?;
                let waiting = crate::durability::DurabilityRoot::with_holder_owner(async {
                    h.root.foreground_demand()
                })
                .await?;
                let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(5);
                while h.root.read_item_loop_ground_for_scope(scope).await.is_ok() {
                    if tokio::time::Instant::now() >= deadline {
                        return Err("the background turn never ended".into());
                    }
                    tokio::time::sleep(std::time::Duration::from_millis(10)).await;
                }
                drop(waiting);
                let view = crate::gameplay_transport::loop_move::foreground_projection_read(
                    &h.root,
                    || h.root.read_item_loop_ground_for_scope(scope),
                    busy,
                )
                .await;
                Ok::<_, Box<dyn std::error::Error>>(view.is_some())
            });
            assert!(crate::durability::DurabilityRoot::with_background_holder(pass).await?);
            h.cleanup().await
        })
    })
}
