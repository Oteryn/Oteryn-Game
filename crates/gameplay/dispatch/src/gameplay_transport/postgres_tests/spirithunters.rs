use super::{
    TestResult,
    spirithunters_fixtures::{NAME, START},
};

#[test]
fn spirithunters_retained_devices_spawn_and_credit_exact_corpses_through_use() -> TestResult {
    let Ok(_admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    super::kill_reward_e2e_fixtures::scenario_thread::run(NAME, || {
        super::quest_world_callbacks_fixtures::scenario(NAME, START, false)
    })
}
