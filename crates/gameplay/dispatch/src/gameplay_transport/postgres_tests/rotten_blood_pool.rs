//! Fandom Rotten Blood Quest, Method. Pay through Bloodshade between STEP attempts.
use super::TestResult;
use super::quest_world_callbacks_fixtures::scenario;
use oteryn_gameplay_quests::quest::world_callbacks::Position;

#[test]
fn rotten_blood_pool_step_refusal_and_replay() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("rotten-pool", || {
        scenario(
            "rotten-blood-entrance",
            Position {
                x: 32953,
                y: 32398,
                floor: -9,
            },
            false,
        )
    })
}
