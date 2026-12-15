use super::{
    TestResult, quest_world_callbacks_fixtures as callbacks, thieves_guild_fixtures::NAME,
};
use oteryn_gameplay_quests::quest::world_callbacks::Position;

#[test]
fn thieves_guild_full_journey_earns_dagger_and_bert_trade() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    drop(admin);
    use super::kill_reward_e2e_fixtures::scenario_thread;
    scenario_thread::run_with_stack(NAME, scenario_thread::LARGE_STACK_BYTES, || {
        callbacks::scenario(
            NAME,
            Position {
                x: 32317,
                y: 32209,
                floor: -8,
            },
            false,
        )
    })
}
