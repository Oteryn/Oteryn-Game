//! Cartography 101: Rotem's map, eighteen charted landmarks and the report.
use super::TestResult;

#[test]
fn cartography_101_map_use_and_rotem_hand_in_postgres() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let start = super::cartography_101_fixtures::start()?;
    super::kill_reward_e2e_fixtures::scenario_thread::run("cartography-101", move || {
        super::quest_world_callbacks_fixtures::scenario(
            super::cartography_101_fixtures::NAME,
            start,
            false,
        )
    })
}
