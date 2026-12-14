use super::*;

#[test]
fn horse_station_paid_rental_rolls_back_on_refusal_and_records_one_lease() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::qengine_rewards_fixtures::scenario(super::horse_station_rental_fixtures::NAME)
}
