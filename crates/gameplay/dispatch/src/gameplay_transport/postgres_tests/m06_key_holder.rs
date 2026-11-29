//! A base-map key action waits for its fenced inventory read under holder contention.
use super::TestResult;

#[test]
fn m06_key_use_with_survives_busy_holder() -> TestResult {
    if crate::bestiary_postgres_harness::configured_admin().is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("m06-key-holder", || {
        super::m06_keys_fixtures::key_scenario(Some((32190, 32432, -8, 1631, 3940)), true)
    })
}
