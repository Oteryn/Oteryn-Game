//! Recovery through real command dispatch and PostgreSQL after terminal release.
use super::TestResult;

#[test]
fn weapon_proficiency_receipt_recovers_committed_select_and_modify_after_fresh_login() -> TestResult
{
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            super::proficiency_modification_fixtures::receipt_scenario().map_err(|e| e.to_string())
        })?
        .join()
        .map_err(|_| "proficiency receipt scenario panicked")?
        .map_err(Into::into)
}

#[test]
fn weapon_proficiency_receipt_reads_through_named_house_custody_postgres() -> TestResult {
    use super::house_balloon_fixtures::{Case, run_case};
    run_case(Case::ResidentProficiencyReceipt)
}
