//! The gated Orc Fortress treasury grants all three source rewards to one claimant.
use super::{TestResult, classic_quest_native_fixtures};

#[test]
fn orc_fortress_from_expertise_door_through_all_three_rewards() -> TestResult {
    classic_quest_native_fixtures::run("orc-fortress-journey")
}
