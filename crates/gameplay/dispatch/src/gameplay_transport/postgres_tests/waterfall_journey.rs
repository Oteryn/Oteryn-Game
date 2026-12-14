//! The pinned pool descent and the pirate cave reward and exit.
use super::{TestResult, classic_quest_native_fixtures};

#[test]
fn waterfall_pool_and_pirate_cave_use_pinned_tiles() -> TestResult {
    classic_quest_native_fixtures::run("waterfall-pool")
}
