//! One character crosses the Demona level door and claims both rings in the ring room.
use super::{TestResult, classic_quest_native_fixtures};

#[test]
fn demona_ring_from_demona_gate_through_both_ring_chests() -> TestResult {
    classic_quest_native_fixtures::run("demona-ring-journey")
}
