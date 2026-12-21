//! Canonical session reads wait for the current holder when the caller permits it.
use super::TestResult;
use super::fixture::{Harness, debug, id};
use super::fresh_session_fixtures::commit_after_runtime_observation;
use super::kill_reward_e2e_fixtures::scenario_thread::run_async;
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::durability::{CheckoutOutcome, DurabilityError, DurabilityRoot};
use crate::foundation::{GameSessionId, GameSessionState};
use std::future::{Future, poll_fn};
use std::task::Poll;

#[test]
fn current_session_waits_while_single_attempt_refuses_a_busy_holder() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    run_async(async |admin| {
        let harness =
            Harness::create_with_admission_seed(admin, "current_session_wait", true, false).await?;
        let now = sqlx::query_scalar("SELECT floor(extract(epoch FROM clock_timestamp()))::bigint")
            .fetch_one(&harness.pool)
            .await?;
        let request = commit_after_runtime_observation(&harness, now, id(40)).await?;
        let session = request.binding().candidate_session;
        let store = FreshAdmissionStore::from_root(harness.root.clone());
        let held = crate::gameplay_transport::fixture_checkout(
            harness.root.checkout_background_semantic_pass(),
        )
        .map_err(debug)?;
        let immediate = store.try_current_session(session).await;
        assert!(immediate.is_err_and(|error| error.is_holder_unavailable()));

        let mut lookup = std::pin::pin!(DurabilityRoot::with_holder_owner(
            store.current_session(session)
        ));
        let first = poll_fn(|cx| Poll::Ready(lookup.as_mut().poll(cx))).await;
        assert!(
            first.is_pending(),
            "the waiting lookup must not refuse while the holder is occupied"
        );
        held.run(|_, _| Box::pin(async { Ok(()) })).await?;
        assert!(
            matches!(
                harness
                    .root
                    .checkout_background_semantic_pass()
                    .checkout_outcome(),
                CheckoutOutcome::Busy(_)
            ),
            "the scheduler must yield the returned holder to the waiting session lookup"
        );
        let current = lookup.await?;
        assert_eq!(current.current_game_session_id(), session);
        assert_eq!(current.session_state(), GameSessionState::Active);
        assert_eq!(current.current_character_lease().generation(), 2);
        crate::gameplay_transport::fixture_checkout(
            harness.root.checkout_background_semantic_pass(),
        )
        .map_err(debug)?
        .run(|_, _| Box::pin(async { Ok(()) }))
        .await?;
        harness.cleanup().await
    })
}

#[test]
fn current_session_refuses_an_unknown_session_after_checkout() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    run_async(async |admin| {
        let harness =
            Harness::create_with_admission_seed(admin, "current_session_unknown", false, false)
                .await?;
        let store = FreshAdmissionStore::from_root(harness.root.clone());
        let unknown = GameSessionId::decode(&id(250)).map_err(debug)?;
        let result = store.current_session(unknown).await;
        assert!(
            matches!(result, Err(DurabilityError::Unavailable)),
            "{result:?}"
        );
        harness.cleanup().await
    })
}
