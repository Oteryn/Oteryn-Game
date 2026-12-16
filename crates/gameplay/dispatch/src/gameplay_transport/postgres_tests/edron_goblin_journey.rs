//! One character drops into the goblin cave and claims both chests.
use super::{TestResult, classic_quest_native_fixtures};

#[test]
fn edron_goblin_from_cave_hole_through_both_chests() -> TestResult {
    classic_quest_native_fixtures::run("edron-goblin-journey")
}
