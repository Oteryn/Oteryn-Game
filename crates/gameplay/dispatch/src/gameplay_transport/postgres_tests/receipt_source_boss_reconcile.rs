//! A stale reconciliation fence cannot prove a prior payment rolled back.
use super::TestResult;

#[test]
fn source_boss_lost_ack_stale_party_retains_wire_owner_postgres() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    super::cwarlock::scenario(admin, 13)
}

#[test]
fn source_boss_direct_retry_stale_party_retains_payment_owner_postgres() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    super::cwarlock::scenario(admin, 14)
}
