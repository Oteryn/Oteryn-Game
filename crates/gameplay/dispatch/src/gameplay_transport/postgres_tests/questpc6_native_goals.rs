//! Personal one-shot goals consume native lethal occurrences, never NPC kill flags.

use super::TestResult;

#[test]
fn questpc6_fibula_native_cavern_goals_capture_replay_refusals_and_cap_eight() -> TestResult {
    super::qengine_rewards_fixtures::scenario_on_large_stack("qengine-rewards-fibula-native-goals")
}
