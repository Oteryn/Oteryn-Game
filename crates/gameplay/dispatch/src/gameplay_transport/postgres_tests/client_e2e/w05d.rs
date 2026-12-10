use super::{TestResult, world_event_fixtures::scenario_client};

#[test]
fn client_e2e_w05d_halloween_and_stale_reset_refusal() -> TestResult {
    scenario_client("Halloween", "Halloween")
}
