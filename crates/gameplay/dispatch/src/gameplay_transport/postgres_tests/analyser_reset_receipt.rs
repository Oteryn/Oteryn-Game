use super::party_membership_fixtures::{HuntCase, run_hunt};

#[test]
fn analyser_party_reset_retry_reuses_durable_operation_outcome() -> super::TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    run_hunt(admin, HuntCase::ResetReceipt)
}
