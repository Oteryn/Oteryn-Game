//! The Mysterious Scroll's exact selected USE and Ferumbras completion gate.
use super::TestResult;
use oteryn_gameplay_quests::quest::world_callbacks::Position;

#[test]
fn rift_runner_requires_completion_and_retains_the_selected_scroll() -> TestResult {
    exercise("questpc7-ferumbras#rift-runner")
}

#[test]
fn rift_runner_inventory_use_grants_once_and_retains_the_selected_scroll() -> TestResult {
    exercise("questpc7-ferumbras#rift-runner-inventory")
}

fn exercise(scenario: &'static str) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run(scenario, move || {
        super::quest_world_callbacks_fixtures::scenario(
            scenario,
            Position { x: 33275, y: 32390, floor: -8 },
            false,
        )
    })
}
