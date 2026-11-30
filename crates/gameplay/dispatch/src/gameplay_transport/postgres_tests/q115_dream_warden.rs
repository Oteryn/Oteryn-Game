use super::TestResult;

#[test]
fn q115_eruaran_needs_next_reset_before_base_and_addons() -> TestResult {
    super::qengine_rewards_fixtures::scenario("qengine-rewards-l8-dream-warden-reset-story")
}
