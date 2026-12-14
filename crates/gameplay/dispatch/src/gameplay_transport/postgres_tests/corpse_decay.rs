//! NIGHT-W1 decision 11 through a real auto-attack kill and the server owner timer.
use super::TestResult;

use super::kill_reward_e2e_fixtures::{scenario_thread, scenario_with_decay};

#[test]
fn corpse_decay_real_kill_timer_retires_contents_preserves_ordinary_ground() -> TestResult {
    scenario_thread::run("corpse-decay-dispatch", || scenario_with_decay(Some(false)))
}

#[test]
fn corpse_decay_timer_reconciles_retired_corpse_after_missed_runtime_update() -> TestResult {
    scenario_thread::run("corpse-decay-reconcile", || scenario_with_decay(Some(true)))
}

#[test]
fn corpse_decay_batch_reselects_after_each_retirement() -> TestResult {
    super::qengine_rewards_fixtures::scenario(super::corpse_decay_fixtures::BATCH_SCENARIO)
}

#[test]
fn corpse_decay_rotates_past_a_failed_retirement() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::qengine_rewards_fixtures::scenario(super::corpse_decay_fixtures::POISON_SCENARIO)
}
