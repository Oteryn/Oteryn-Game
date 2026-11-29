//! The kill-seal read is a pre-commit step of one logout.
use super::*;
use crate::gameplay_transport::kill_reward::{KillRelease, ReleaseEnd};
use std::{
    future::{Future, poll_fn},
    task::Poll,
};

#[test]
fn w06_logout_kill_seal_waits_for_a_transient_holder() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::super::kill_reward_e2e_fixtures::scenario_thread::run_async(async |admin| {
        let h = Harness::create_with_admission_seed(admin, "w06_kill_seal", true, false).await?;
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
        let session = dependencies.admitted.game_session_id;

        let held = owner.root.try_issue_background_semantic_pass()?;
        eprintln!("W06 POSTGRES_CASE_STARTED logout_kill_seal");
        let mark = {
            let mut releasing = Box::pin(owner.seal_kill_rewards(session));
            assert!(
                poll_fn(|cx| Poll::Ready(releasing.as_mut().poll(cx)))
                    .await
                    .is_pending(),
                "a temporarily held durability owner must not defer the kill seal"
            );
            assert!(owner.runtime.try_lock().is_ok());
            held.run(|_, _| Box::pin(async { Ok(()) })).await?;
            let KillRelease::Send(Some(mark)) = releasing.await else {
                return Err("the active session's kill seal did not complete".into());
            };
            mark
        };
        owner
            .settle_kill_release(Some(mark), ReleaseEnd::Retryable)
            .await;
        eprintln!("W06 POSTGRES_CASE_EXECUTED logout_kill_seal");
        drop(owner);
        drop(authority);
        drop(seal);
        h.cleanup().await
    })
}
