use super::TestResult;

#[test]
fn new_frontier_mission_ten_unlocks_cael_and_zao() -> TestResult {
    super::qengine_rewards_fixtures::scenario("qengine-rewards-m39-tomes-new-horizons")
}
