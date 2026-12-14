//! Command 181 preserves pending DustLimit-only reservations and their budgets.
use super::*;

#[test]
fn forge_postgres_legacy_dust_limit_refuses_new_login_without_charge() -> TestResult {
    super::super::kill_reward_e2e_fixtures::scenario_thread::run("forge-legacy-login", || {
        support::scenario(Case::LegacyLogin)
    })
}

#[test]
fn forge_postgres_legacy_retry_exhaustion_cannot_reset_through_command181() -> TestResult {
    super::super::kill_reward_e2e_fixtures::scenario_thread::run("forge-legacy-budget", || {
        support::scenario(Case::LegacyBudget)
    })
}
