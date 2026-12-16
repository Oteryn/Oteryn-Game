//! Ottokar's distinct hand-ins and the shared saved-day epidemic.
use super::TestResult;
use super::qengine_rewards_fixtures;

#[test]
fn swamp_fever_donation_debits_once_and_prevents_next_saved_outbreak() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    qengine_rewards_fixtures::scenario("qengine-rewards-swamp-fever")
}
