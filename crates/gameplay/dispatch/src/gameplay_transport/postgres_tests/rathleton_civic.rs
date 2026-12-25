use super::TestResult;
use oteryn_gameplay_quests::quest::world_callbacks::Position;

#[test]
fn rathleton_civic_marvin_spends_rights_and_promotes_through_squire() -> TestResult {
    scenario("qengine-rewards-civic-rathleton-journey")
}

#[test]
fn rathleton_civic_replay_and_reused_confirmation_tally_once() -> TestResult {
    scenario("qengine-rewards-civic-rathleton-replay")
}

fn scenario(name: &'static str) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run(name, move || {
        super::quest_world_callbacks_fixtures::scenario(
            name, Position { x: 33294, y: 31677, floor: -15 }, false,
        )
    })
}
