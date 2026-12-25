use super::TestResult;
use super::m01b_explore_fixtures::iceberg_raid::{CROSSING, JOURNEY};

#[test]
fn chakoya_iceberg_raid_crossing_kills_chamber_and_patrol() -> TestResult {
    if crate::bestiary_postgres_harness::configured_admin().is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("chakoya-iceberg-raid", || {
        super::quest_world_callbacks_fixtures::scenario(JOURNEY, CROSSING, false)
    })
}
