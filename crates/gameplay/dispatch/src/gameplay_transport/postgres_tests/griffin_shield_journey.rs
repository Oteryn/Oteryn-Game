//! One character crosses the Demona level door and claims all three griffin shield rewards.
use super::{TestResult, classic_quest_native_fixtures};

#[test]
fn griffin_shield_from_demona_gate_through_all_three_chests() -> TestResult {
    classic_quest_native_fixtures::run("griffin-shield-journey")
}
