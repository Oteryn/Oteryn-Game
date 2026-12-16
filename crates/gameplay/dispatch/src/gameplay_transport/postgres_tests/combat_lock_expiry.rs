use super::TestResult;
use super::kill_reward_e2e_fixtures::{scenario_thread, scenario_with_logout_block};

#[test]
fn corpse_loot_does_not_extend_combat_lock_and_expiry_publishes_while_map_is_busy() -> TestResult {
    run_case(true)
}

#[test]
fn idle_combat_lock_expiry_publishes_after_one_aggression() -> TestResult {
    run_case(false)
}

fn run_case(loot_corpse: bool) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    scenario_thread::run("combat-lock-expiry", move || {
        scenario_with_logout_block(loot_corpse)
    })
}
