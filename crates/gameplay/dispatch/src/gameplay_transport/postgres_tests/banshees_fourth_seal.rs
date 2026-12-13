//! The pinned altar and flame through the live item move and movement callers.
use super::{
    TestResult,
    quest_world_callbacks_fixtures::{callback, scenario},
};

#[test]
fn banshees_fourth_seal_consumes_only_blood_and_emits_ground_add_once() -> TestResult {
    run_case("banshees-fourth-seal")
}

#[test]
fn banshees_fourth_seal_settles_a_poured_blood_pool() -> TestResult {
    run_case("banshees-fourth-seal-splash")
}

fn run_case(name: &'static str) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run(name, move || {
        let row = callback("banshees-fourth-seal")?;
        scenario(name, row.selector.position.ok_or("flame")?, false)
    })
}
