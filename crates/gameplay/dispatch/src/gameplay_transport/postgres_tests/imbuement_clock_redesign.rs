//! Fenced clock regressions at the durable checkpoint and live effect owners.
use super::TestResult;
use super::imbuement_fixtures::{elapsed::Case, scenario};

#[test]
fn blocked_imbuement_writes_bound_snake_skin_crash_rollback() -> TestResult {
    run(Case::BlockedCheckpoint)
}

#[test]
fn committed_imbuement_expiry_removes_protection_when_refresh_times_out_dispatch() -> TestResult {
    run(Case::ExpiryRefreshTimeout)
}

#[test]
fn unequip_worn_read_timeout_commits_debit_and_allows_release() -> TestResult {
    run(Case::UnequipReadTimeout)
}

fn run(case: Case) -> TestResult {
    if crate::bestiary_postgres_harness::configured_admin().is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(256 << 20)
        .spawn(move || {
            scenario(true, Some(case), false, false, false).map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "imbuement clock scenario panic")??;
    Ok(())
}
