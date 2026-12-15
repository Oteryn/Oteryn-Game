//! Fenced Blood Brothers USE and STEP through the game transport.
use super::{
    TestResult,
    quest_world_callbacks_fixtures::{callback, scenario},
};

#[test]
fn blood_brothers_tear_debits_selected_tool_and_deploys_once() -> TestResult {
    run_case("blood-brothers-arthei-tear")
}

#[test]
fn blood_brothers_step_without_exact_fluid_leaves_statue_and_room_intact() -> TestResult {
    run_case("blood-brothers-marziel-blood")
}

fn run_case(name: &'static str) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run(name, move || {
        let callback = callback(name)?;
        scenario(
            name,
            callback.selector.position.ok_or("quest placement")?,
            false,
        )
    })
}
