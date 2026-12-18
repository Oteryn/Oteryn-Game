use super::TestResult;
use super::beregar_journey_fixtures::{NAME, at};

#[test]
fn beregar_full_journey_earns_firewalker_boots() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    super::kill_reward_e2e_fixtures::scenario_thread::run(NAME, move || {
        drop(admin);
        super::quest_world_callbacks_fixtures::scenario(NAME, at(32611, 31497, -14), false)
    })
}
