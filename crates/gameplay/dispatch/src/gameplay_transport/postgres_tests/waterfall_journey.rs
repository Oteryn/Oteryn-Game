//! One claimant steps through the waterfall callbacks and opens the pirate chest.
use super::{TestResult, classic_quest_native_fixtures};

#[test]
fn waterfall_from_cliff_through_pirate_chest_and_exit() -> TestResult {
    classic_quest_native_fixtures::run("waterfall-journey")
}
