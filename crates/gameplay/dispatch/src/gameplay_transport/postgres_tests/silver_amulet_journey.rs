use super::TestResult;
use super::silver_amulet_journey_fixtures::{Route, Stage, journey, tile};

use oteryn_protocol_oteryn::world_spatial::StepDirection::North;

#[test]
fn silver_amulet_full_journey() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("silver-amulet", || {
        journey(Route {
            slug: "silver_amulet",
            start: tile(32503, 32267, 7),
            minimum: tile(32503, 32266, 9),
            maximum: tile(32508, 32273, 7),
            stages: &[
                // Shovel the surface entrance and descend to the first cellar.
                Stage::dig(3457, tile(32503, 32266, 7), North, tile(32503, 32266, 8)),
                Stage::walk_to(tile(32508, 32273, 9)),
                Stage::walk_to(tile(32507, 32269, 9)),
            ],
        })
    })
}
