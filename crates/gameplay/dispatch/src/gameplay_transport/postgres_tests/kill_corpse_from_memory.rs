//! A native Rat kill with the background save on.
use super::TestResult;
use super::kill_reward_e2e_fixtures::{scenario_thread, scenario_with_listed_corpse};

#[test]
fn the_corpse_of_a_kill_is_shown_before_it_is_saved_postgres() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    scenario_thread::run("kill-corpse-from-memory", scenario_with_listed_corpse)
}
