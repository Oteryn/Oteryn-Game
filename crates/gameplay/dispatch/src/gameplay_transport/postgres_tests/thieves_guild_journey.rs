use super::TestResult;
use super::quest_world_callbacks_fixtures::scenario;

#[test]
fn thieves_guild_full_journey_earns_dagger_and_bert_trade() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    use oteryn_gameplay_quests::quest::world_callbacks::Position;
    let name = super::q115_thieves_guild_fixtures::NAME;
    use super::kill_reward_e2e_fixtures::scenario_thread;
    scenario_thread::run_with_stack(name, scenario_thread::LARGE_STACK_BYTES, move || {
        scenario(
            name,
            Position {
                x: 32318,
                y: 32209,
                floor: -8,
            },
            false,
        )
    })
}
