//! Retained pending attempts across content cutover, and unreceipted SQL refusals.
use super::*;

#[test]
fn forge_postgres_pending_attempt_retains_revision_change_refusal_without_spending() -> TestResult {
    super::super::kill_reward_e2e_fixtures::scenario_thread::run("forge-revision", || {
        support::scenario(Case::RevisionChanged)
    })
}

#[test]
fn forge_postgres_committed_attempt_is_not_repeated_after_a_revision_change() -> TestResult {
    super::super::kill_reward_e2e_fixtures::scenario_thread::run("forge-revision-replay", || {
        support::scenario(Case::RevisionChangedAfterCommit)
    })
}

/// The reply of a committed command is lost and its World is cut over to the next release
/// before the player logs in again. The repeated command charges and mints nothing.
#[test]
fn forge_postgres_committed_attempt_is_not_repeated_after_a_world_cutover() -> TestResult {
    super::super::kill_reward_e2e_fixtures::scenario_thread::run("forge-cutover-replay", || {
        support::scenario(Case::WorldCutoverAfterCommit)
    })
}

#[test]
fn forge_postgres_sql_rejects_unreceipted_tier_and_core_changes() -> TestResult {
    super::super::kill_reward_e2e_fixtures::scenario_thread::run("forge-sql-guards", || {
        support::scenario(Case::SqlGuards)
    })
}

#[test]
fn forge_postgres_pending_dust_limit_never_requotes_after_another_paid_upgrade() -> TestResult {
    super::super::kill_reward_e2e_fixtures::scenario_thread::run("forge-dust-stage", || {
        support::scenario(Case::DustStageChanged)
    })
}
