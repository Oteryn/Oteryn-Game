use super::TestResult;
use super::kill_reward_e2e_fixtures::{scenario_thread, scenario_with_logout_block};

#[test]
fn idle_combat_lock_expiry_publishes_after_one_aggression() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    scenario_thread::run("combat-lock-expiry", scenario_with_logout_block)
}
