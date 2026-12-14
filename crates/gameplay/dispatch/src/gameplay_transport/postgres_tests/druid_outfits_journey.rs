//! Ceiron's chain task opens the amulet door to the wolf tooth chain.
use super::{TestResult, classic_quest_native_fixtures};

#[test]
fn druid_outfits_from_ceiron_task_through_amulet_door_chain() -> TestResult {
    classic_quest_native_fixtures::run("druid-outfits-journey")
}
