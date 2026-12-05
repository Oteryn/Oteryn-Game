use super::fixture::{Harness, debug, run};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::gameplay_transport::{detect_parked_command, fixture_checkout};

#[test]
fn kill_drain_preserves_busy_from_boss_reconciliation() -> TestResult {
    super::kill_reward_e2e_fixtures::scenario_thread::run("kill-drain-holder", || {
        run(async |admin| {
            let h = Harness::create_with_admission_seed(admin, "kill_drain_holder", true, false).await?;
            prepare_current_session(&h).await?;
            let seal = h.recovery.seal_current().map_err(debug)?;
            let authority = h.root.open_character_authority(&seal).await.map_err(debug)?;
            let deps = Dependencies::new()?;
            let owner = deps.owner(&h, &authority);
            let held = fixture_checkout(h.root.checkout_semantic_pass())?;
            let result = detect_parked_command(owner.drain_kill_rewards_typed(deps.admitted.game_session_id)).await;
            assert!(matches!(result, Ok(Err(_))), "busy boss reconciliation lost its holder error: {result:?}");
            held.run(|_, _| Box::pin(async { Ok(()) })).await?;
            drop(owner);
            drop(authority);
            drop(seal);
            h.cleanup().await
        })
    })
}
