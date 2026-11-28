//! Rotem Valos, the carried-map USEs, and the guild report run through dispatch.
use super::TestResult;

#[test]
fn cartography_rotem_valos_requires_native_map_admission() -> TestResult {
    super::qengine_rewards_fixtures::scenario(super::cartography_101_fixtures::NAME)
}
