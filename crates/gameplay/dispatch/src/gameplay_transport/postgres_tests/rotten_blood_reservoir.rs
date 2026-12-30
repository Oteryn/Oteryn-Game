//! Crystal creaturescripts_putrefactory-x.lua:155-220 and Fandom Putrefactory.
use super::TestResult;
use oteryn_gameplay_quests::quest::world_callbacks::Position;

#[test]
fn putrefactory_reservoir_use_replay_and_cooldown() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("rotten-reservoir", || {
        super::quest_world_callbacks_fixtures::scenario(
            "rotten-putrefactory-charge-1-add",
            Position {
                x: 34081,
                y: 31704,
                floor: -14,
            },
            false,
        )
    })
}
