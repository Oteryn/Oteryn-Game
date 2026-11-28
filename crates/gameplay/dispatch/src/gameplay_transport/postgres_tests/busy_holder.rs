//! NODEBOOT-1: admission entry steps and command gating reads wait for a busy durability
//! holder instead of refusing at once.
use super::fixture::{Harness, debug, run};
use super::{Dependencies, TestResult, prepare_current_session, track};
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::foundation::AuthenticatedTransportRefV1;
use crate::gameplay_transport::AdmissionRetryBudget;
use crate::gameplay_transport::composed_admission::FIRST_ENTRY_GOURMET_CHECKOUT;
use crate::gameplay_transport::connection::FirstEntryOutcome;
use crate::gameplay_transport::connection::FreshAdmissionAuthority;
use std::time::Duration;

#[test]
fn a_committed_actor_enters_after_a_busy_holder_is_returned_postgres() -> TestResult {
    committed_actor_enters_after_busy_holder(EntryContention::Initial)
}

#[test]
fn g17_first_entry_uses_the_final_partial_holder_window_postgres() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    drop(admin);
    committed_actor_enters_after_busy_holder(EntryContention::FinalWindow)
}

#[test]
fn w10_first_entry_retries_gourmet_checkout_without_restarting_entry_postgres() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    drop(admin);
    committed_actor_enters_after_busy_holder(EntryContention::Gourmet)
}

enum EntryContention {
    Initial,
    FinalWindow,
    Gourmet,
}

fn committed_actor_enters_after_busy_holder(contention: EntryContention) -> TestResult {
    super::kill_reward_e2e_fixtures::scenario_thread::run("first-entry-busy-holder", move || {
        run(async move |admin| {
            let h =
                Harness::create_with_admission_seed(admin, "first_entry_busy_holder", false, false)
                    .await?;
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
            let mut budget = AdmissionRetryBudget::for_root(&session, &h.root);
            if matches!(contention, EntryContention::FinalWindow) {
                // The holder returns before the deadline, but a whole backoff would overshoot.
                budget.backoff = Duration::from_secs(1);
                budget.deadline = tokio::time::Instant::now() + Duration::from_millis(800);
            }
            let entry = Box::pin(owner.enter_committed_actor(
                &budget,
                &request,
                session,
                AuthenticatedTransportRefV1::decode(&[9; 16]).map_err(debug)?,
                dependencies.actor,
            ));
            let (outcome, item_fence, _) = match contention {
                EntryContention::Gourmet => enter_with_busy_gourmet(&h.root, entry).await?,
                EntryContention::Initial | EntryContention::FinalWindow => {
                    let busy_for = match contention {
                        EntryContention::FinalWindow => Duration::from_millis(100),
                        // Past the entire blind retry span the first entry used to have.
                        _ => Duration::from_millis(1_500),
                    };
                    let busy = hold_holder(&h.root, busy_for)?;
                    let result = entry.await;
                    busy.await??;
                    result
                }
            };
            assert!(
                matches!(
                    outcome,
                    FirstEntryOutcome::Positioned | FirstEntryOutcome::Reconciled
                ),
                "first entry must succeed after the holder returns: {outcome:?}"
            );
            assert!(item_fence.is_some());
            drop(owner);
            drop(seal);
            h.cleanup().await
        })
    })
}

async fn enter_with_busy_gourmet<T>(
    root: &crate::durability::DurabilityRoot,
    entry: impl std::future::Future<Output = T>,
) -> TestResult<T> {
    use std::sync::Arc;
    use tokio::sync::Notify;

    let barrier = Arc::new((Notify::new(), Notify::new()));
    tokio::time::timeout(Duration::from_secs(10), FIRST_ENTRY_GOURMET_CHECKOUT.scope(
        barrier.clone(),
        async {
            let mut entry = std::pin::pin!(entry);
            tokio::select! {
                () = barrier.0.notified() => {}
                _ = &mut entry => return Err("first entry ended before gourmet checkout".into()),
            }
            let busy = hold_holder(root, Duration::from_millis(300))?;
            barrier.1.notify_one();
            let result = tokio::select! {
                result = &mut entry => Ok(result),
                () = barrier.0.notified() => Err("gourmet checkout must retry without restarting first entry".into()),
            };
            busy.await??;
            result
        },
    )).await?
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
            let held = h.root.try_issue_background_semantic_pass().map_err(debug)?;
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
                        h.root.try_issue_background_semantic_pass(),
                        Err(crate::durability::DurabilityError::RootUnavailable)
                    ));
                }
                assert_eq!(opening.await, Some(()));
            }
            // A completed admission must release its preference for ordinary scheduled work.
            h.root
                .try_issue_background_semantic_pass()?
                .run(|_, _| Box::pin(async { Ok(()) }))
                .await?;
            drop(owner);
            drop(seal);
            h.cleanup().await
        })
    })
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
            dependencies.initialize(&owner).await;
            owner
                .runtime
                .lock()
                .await
                .initialize_first_entry_position(dependencies.actor)
                .map_err(debug)?;
            track(&owner, &dependencies)?;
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
            let held = h.root.try_issue_semantic_pass()?;
            assert!(matches!(
                owner.activity_transfer_input(admitted).await,
                Err(crate::durability::DurabilityError::RootUnavailable)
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
    let held = root.try_issue_background_semantic_pass().map_err(debug)?;
    let operation = crate::durability::DurabilityRoot::with_holder_owner(operation);
    let mut operation = std::pin::pin!(operation);
    let first = std::future::poll_fn(|cx| Poll::Ready(operation.as_mut().poll(cx))).await;
    assert!(first.is_pending(), "a busy guard must await the holder");
    held.run(|_, _| Box::pin(async { Ok(()) })).await?;
    for _ in 0..16 {
        assert!(matches!(
            root.try_issue_background_semantic_pass(),
            Err(crate::durability::DurabilityError::RootUnavailable)
        ));
    }
    let result = operation.await;
    root.try_issue_background_semantic_pass()?
        .run(|_, _| Box::pin(async { Ok(()) }))
        .await?;
    Ok(result)
}

fn hold_holder(
    root: &crate::durability::DurabilityRoot,
    hold: Duration,
) -> TestResult<tokio::task::JoinHandle<Result<(), crate::durability::DurabilityError>>> {
    let pass = root.try_issue_semantic_pass().map_err(debug)?;
    Ok(tokio::spawn(pass.run(move |_holder, _deadline| {
        Box::pin(async move {
            tokio::time::sleep(hold).await;
            Ok(())
        })
    })))
}
