use super::TestResult;

#[test]
fn rookie_pile_revision_wait_leaves_channel_free_for_push() -> TestResult {
    super::q115_rookie_mission02_fixtures::scenario("revision_push")
}
