//! The chat console's level lookup parks behind a busy holder instead of refusing the command.
use super::fixture::{Harness, debug, run};
use super::holder_wait_fixtures::parks_behind_a_busy_holder;
use super::{Dependencies, TestResult, prepare_current_session};
use crate::gameplay_transport::capabilities::{
    PRODUCTION_OFFERED_CAPABILITIES, SelectedCapabilities,
};
use crate::gameplay_transport::connection::FreshAdmissionAuthority;

#[test]
fn console_levels_park_behind_a_busy_holder() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("console-levels-busy", || {
        run(async |admin| scenario(admin).await)
    })
}

async fn scenario(admin: String) -> TestResult {
    let h = Harness::create_with_admission_seed(admin, "console_levels_busy", true, false).await?;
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
    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(PRODUCTION_OFFERED_CAPABILITIES, &[1, 7])
            .ok_or("chat capability")?;
    assert!(admitted.continuity.selected_capabilities.contains(7));
    owner
        .states
        .chat
        .admit(admitted.game_session_id, "Fixture Hero", owner.owner_now());
    let name: String = sqlx::query_scalar("SELECT name FROM game_character_roots")
        .fetch_one(&h.pool)
        .await?;
    let free = owner.console_levels(admitted, vec![name.clone()]).await;
    assert!(matches!(free.as_deref(), Some([Some(_)])), "{free:?}");
    parks_behind_a_busy_holder(&owner, owner.console_levels(admitted, vec![name.clone()])).await?;
    let repeated = owner.console_levels(admitted, vec![name]).await;
    assert_eq!(repeated, free);
    drop(owner);
    drop(authority);
    drop(seal);
    h.cleanup().await?;
    Ok(())
}
