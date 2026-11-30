use super::TestResult;
use super::q115_firewater_fixtures::SCENARIO;
use oteryn_gameplay_quests::quest::world_callbacks::Position;

#[test]
fn firewater_rejects_wrong_fluid_and_consumes_one_beer_pot_on_replayable_completion() -> TestResult
{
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
