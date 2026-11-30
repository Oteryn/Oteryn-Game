use super::{TestResult, pvp_live_fixtures::scenario};

#[test]
fn pvp_amulet_selection_retries_changed_equipment() -> TestResult {
    super::kill_reward_e2e_fixtures::scenario_thread::run("pvp-amulet-io", || scenario(22))
}

#[test]
fn pvp_amulet_pre_swing_retries_changed_equipment() -> TestResult {
    super::kill_reward_e2e_fixtures::scenario_thread::run("pvp-amulet-io", || scenario(23))
}

#[test]
fn pvp_amulet_fresh_impact_retries_changed_equipment() -> TestResult {
    super::kill_reward_e2e_fixtures::scenario_thread::run("pvp-amulet-io", || scenario(24))
}

#[test]
fn pvp_amulet_queued_impact_retries_changed_equipment() -> TestResult {
    super::kill_reward_e2e_fixtures::scenario_thread::run("pvp-amulet-io", || scenario(25))
}

#[test]
fn pvp_amulet_charged_commit_retries_changed_equipment() -> TestResult {
    super::kill_reward_e2e_fixtures::scenario_thread::run("pvp-amulet-io", || scenario(26))
}

#[test]
fn pvp_amulet_worn_row_lock_does_not_block_another_players_push() -> TestResult {
    super::kill_reward_e2e_fixtures::scenario_thread::run("pvp-amulet-io", || scenario(27))
}

#[test]
fn pvp_amulet_relation_lock_after_staging_is_retryable() -> TestResult {
    super::kill_reward_e2e_fixtures::scenario_thread::run("pvp-amulet-io", || scenario(28))
}

#[test]
fn pvp_amulet_selection_rechecks_target_retired_after_staging() -> TestResult {
    super::kill_reward_e2e_fixtures::scenario_thread::run("pvp-amulet-io", || scenario(29))
}

#[test]
fn pvp_amulet_pre_swing_rechecks_modes_after_staging() -> TestResult {
    super::kill_reward_e2e_fixtures::scenario_thread::run("pvp-amulet-io", || scenario(30))
}

#[test]
fn pvp_amulet_queued_impact_rechecks_modes_after_staging() -> TestResult {
    super::kill_reward_e2e_fixtures::scenario_thread::run("pvp-amulet-io", || scenario(31))
}
