//! One character clears the Hero Cave guardians and earns every source reward.
use super::{TestResult, classic_quest_native_fixtures};

#[test]
fn vampire_shield_from_hero_cave_through_all_three_rewards() -> TestResult {
    classic_quest_native_fixtures::run("vampire-shield-journey")
}
