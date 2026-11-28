//! The admitted boss and the treasure chest use the ordinary combat and USE owners.
use super::TestResult;
use oteryn_gameplay_quests::quest::world_callbacks::Position;

#[test]
fn asura_palace_flaming_orchid_unlocks_the_treasure() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("asura-palace-finale", || {
        super::quest_world_callbacks_fixtures::scenario(
            "engenc-asura-native-s5",
            Position {
                x: 32954,
                y: 32682,
                floor: -2,
            },
            false,
        )
    })
}
