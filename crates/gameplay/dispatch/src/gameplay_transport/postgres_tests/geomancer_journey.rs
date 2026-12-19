//! One claimant enters the Mount Sternum cave, walks six floors down and opens the cache.
use super::{TestResult, classic_quest_native_fixtures};

#[test]
fn geomancer_from_the_cave_entry_down_to_the_cache() -> TestResult {
    classic_quest_native_fixtures::run("geomancer-journey")
}
