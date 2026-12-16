use super::TestResult;

#[test]
fn gnomadness_grants_ripptor_once_at_unlocked_hazard_six() -> TestResult {
    super::qengine_rewards_fixtures::scenario(super::s06_ripptor_fixtures::NAME)
}
