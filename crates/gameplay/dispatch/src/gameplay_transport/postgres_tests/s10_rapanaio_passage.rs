//! The Isle of Evil's first voyage joins quest progression and durable arrival.
use super::TestResult;
use super::questpc8_npc_teleport_story_fixtures::RAPANAIO;
use oteryn_gameplay_quests::quest::world_callbacks::Position;

#[test]
fn s10_rapanaio_passage_requires_mission_and_commits_arrival_once() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run(RAPANAIO, || {
        super::quest_world_callbacks_fixtures::scenario(
            RAPANAIO,
            Position {
                x: 32669,
                y: 31458,
                floor: -6,
            },
            false,
        )
    })
}
