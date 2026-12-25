//! One character drops through the trapdoor and claims the doublet in the cellar.
use super::{TestResult, classic_quest_native_fixtures};

#[test]
fn doublet_from_trapdoor_through_cellar_barrel() -> TestResult {
    classic_quest_native_fixtures::run("doublet-journey")
}
