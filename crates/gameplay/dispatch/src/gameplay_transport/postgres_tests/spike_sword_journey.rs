use super::TestResult;
use super::silver_amulet_journey_fixtures::{Route, Stage, journey, tile};

use oteryn_protocol_oteryn::world_spatial::StepDirection::{North, West};

#[test]
fn spike_sword_full_journey() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("spike-sword", || {
        journey(Route {
            slug: "spike_sword",
            start: tile(32594, 32068, 7),
            minimum: tile(32568, 32062, 12),
            maximum: tile(32598, 32104, 7),
            stages: &[
                // Open the Mount Sternum cave with a shovel.
                Stage::dig(3457, tile(32594, 32067, 7), North, tile(32594, 32067, 8)),
                Stage::walk_to(tile(32598, 32066, 9)),
                Stage::walk_to(tile(32596, 32068, 9)),
                Stage::dig(3456, tile(32595, 32068, 9), West, tile(32595, 32068, 10)),
                Stage::walk_to(tile(32587, 32070, 11)),
                Stage::walk_to(tile(32581, 32103, 11)),
                Stage::dig(3456, tile(32580, 32103, 11), West, tile(32580, 32103, 12)),
                Stage::walk_to(tile(32569, 32085, 12)),
            ],
        })
    })
}
