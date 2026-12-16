//! One character walks to the elephant tusk chest and claims both tusks.
use super::{TestResult, classic_quest_native_fixtures};

#[test]
fn elephant_tusk_from_surface_through_tusk_chest() -> TestResult {
    classic_quest_native_fixtures::run("elephant-tusk-journey")
}
