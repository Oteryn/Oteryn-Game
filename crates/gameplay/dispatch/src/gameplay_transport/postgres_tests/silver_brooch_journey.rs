use super::TestResult;
use super::silver_amulet_journey_fixtures::{Route, Stage, journey, tile};

use oteryn_protocol_oteryn::world_spatial::StepDirection::South;

#[test]
fn silver_brooch_full_journey() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("silver-brooch", || {
        journey(Route {
            slug: "silver_brooch",
            start: tile(32700, 31992, 7),
            minimum: tile(32695, 31975, 11),
            maximum: tile(32780, 32017, 7),
            stages: &[
                // Green Claw Swamp pitfall, then the two open cave descents.
                Stage::walk_to(tile(32700, 31991, 8)),
                Stage::walk_to(tile(32734, 31982, 9)),
                Stage::walk_to(tile(32736, 31993, 10)),
                Stage::walk_to(tile(32775, 32011, 10)),
                // Pick open the mummy chamber and walk to the coffin.
                Stage::dig(3456, tile(32775, 32012, 10), South, tile(32775, 32012, 11)),
                Stage::walk_to(tile(32775, 32007, 11)),
            ],
        })
    })
}
