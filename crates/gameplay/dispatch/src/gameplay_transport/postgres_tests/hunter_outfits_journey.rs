//! Elane's task opens the door to the crossbow.
use super::{TestResult, classic_quest_native_fixtures};

#[test]
fn hunter_outfits_from_elane_task_through_crossbow_door() -> TestResult {
    classic_quest_native_fixtures::run("hunter-outfits-journey")
}
