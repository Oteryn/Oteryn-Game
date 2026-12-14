//! One character walks the sewer to the dead explorer and takes the brooch.
use super::{TestResult, classic_quest_native_fixtures};

#[test]
fn explorer_brooch_from_sewer_through_dead_explorer() -> TestResult {
    classic_quest_native_fixtures::run("explorer-brooch-journey")
}
