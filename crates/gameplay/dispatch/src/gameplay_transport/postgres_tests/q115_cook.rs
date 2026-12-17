use super::TestResult;
use super::q115_cook_fixtures::SCENARIO;
use oteryn_gameplay_quests::quest::world_callbacks::Position;

#[test]
fn cook_acceptance_replays_and_early_completion_is_refused() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run(SCENARIO, || {
        super::quest_world_callbacks_fixtures::scenario(
            SCENARIO,
            Position {
                x: 7,
                y: 1,
                floor: -7,
            },
            false,
        )
    })
}
