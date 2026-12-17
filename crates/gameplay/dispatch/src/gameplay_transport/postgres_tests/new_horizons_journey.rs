use super::TestResult;

#[test]
fn new_frontier_mission_ten_unlocks_cael_and_zao() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::qengine_rewards_fixtures::scenario("qengine-rewards-m39-tomes-new-horizons")
}
