use super::{TestResult, pvp_live_fixtures::scenario};

#[test]
fn pvp_amulet_selection_retries_changed_equipment() -> TestResult {
    super::kill_reward_e2e_fixtures::scenario_thread::run("pvp-amulet-io", || scenario(100 + 22))
}

#[test]
fn pvp_amulet_selection_rechecks_modes_after_staging() -> TestResult {
    super::kill_reward_e2e_fixtures::scenario_thread::run("pvp-amulet-io", || scenario(134))
}

#[test]
fn pvp_amulet_pre_swing_retries_changed_equipment() -> TestResult {
    super::kill_reward_e2e_fixtures::scenario_thread::run("pvp-amulet-io", || scenario(100 + 23))
}

#[test]
fn pvp_amulet_fresh_impact_retries_changed_equipment() -> TestResult {
    super::kill_reward_e2e_fixtures::scenario_thread::run("pvp-amulet-io", || scenario(100 + 24))
}

#[test]
fn pvp_amulet_selection_reads_the_target_without_the_channel() -> TestResult {
    super::kill_reward_e2e_fixtures::scenario_thread::run("pvp-amulet-io", || scenario(100 + 35))
}

#[test]
fn pvp_amulet_queued_impact_retries_changed_equipment() -> TestResult {
    super::kill_reward_e2e_fixtures::scenario_thread::run("pvp-amulet-io", || scenario(100 + 25))
}

#[test]
fn pvp_amulet_charged_commit_retries_changed_equipment() -> TestResult {
    super::kill_reward_e2e_fixtures::scenario_thread::run("pvp-amulet-io", || scenario(100 + 26))
}

#[test]
fn pvp_amulet_worn_row_lock_does_not_block_another_players_push() -> TestResult {
    super::kill_reward_e2e_fixtures::scenario_thread::run("pvp-amulet-io", || scenario(100 + 27))
}

#[test]
fn pvp_amulet_relation_lock_after_staging_is_retryable() -> TestResult {
    super::kill_reward_e2e_fixtures::scenario_thread::run("pvp-amulet-io", || scenario(100 + 28))
}

#[test]
fn pvp_amulet_selection_rechecks_target_retired_after_staging() -> TestResult {
    super::kill_reward_e2e_fixtures::scenario_thread::run("pvp-amulet-io", || scenario(100 + 29))
}

#[test]
fn pvp_amulet_pre_swing_rechecks_modes_after_staging() -> TestResult {
    super::kill_reward_e2e_fixtures::scenario_thread::run("pvp-amulet-io", || scenario(100 + 30))
}

#[test]
fn pvp_amulet_queued_impact_rechecks_modes_after_staging() -> TestResult {
    super::kill_reward_e2e_fixtures::scenario_thread::run("pvp-amulet-io", || scenario(100 + 31))
}

#[test]
fn pvp_selection_cannot_overwrite_a_newer_stop() -> TestResult {
    super::kill_reward_e2e_fixtures::scenario_thread::run("pvp-stop", || scenario(132))
}

#[test]
fn pvp_cancelled_impact_does_not_debit_defence_or_charges() -> TestResult {
    super::kill_reward_e2e_fixtures::scenario_thread::run("pvp-cancel", || scenario(133))
}
