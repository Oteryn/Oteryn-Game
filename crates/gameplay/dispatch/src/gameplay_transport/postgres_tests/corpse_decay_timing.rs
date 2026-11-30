use super::TestResult;
use super::kill_reward_e2e_fixtures::{
    scenario_thread, scenario_with_live_condition_tick, scenario_with_live_rat_decay,
    scenario_with_rat_decay_timing,
};

#[test]
fn corpse_decay_transform_commits_at_due_tick() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    scenario_thread::run("rat-corpse-due-tick", || {
        scenario_with_rat_decay_timing(false)
    })
}

#[test]
fn contended_holder_does_not_delay_transform_past_one_tick() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    scenario_thread::run("rat-corpse-busy-tick", || {
        scenario_with_rat_decay_timing(true)
    })
}

#[test]
fn decay_transform_commits_on_due_tick_while_holder_busy() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    scenario_thread::run("rat-corpse-live-busy-tick", || scenario_with_live_rat_decay(false))
}

#[test]
fn corpse_decay_deferred_logs_reason_and_retry() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    scenario_thread::run("rat-corpse-live-log", || scenario_with_live_rat_decay(true))
}

#[test]
fn condition_tick_processed_on_due_tick_while_holder_busy() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    scenario_thread::run("player-condition-live-busy-tick", scenario_with_live_condition_tick)
}
