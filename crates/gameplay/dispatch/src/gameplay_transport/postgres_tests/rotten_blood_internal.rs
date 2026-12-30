use super::TestResult;
use oteryn_gameplay_quests::quest::world_callbacks::Position;

// zimbadev/crystalserver@201189f871d23597b82caf88fd611454a2ddefb8:
// data-global/scripts/quests/rotten_blood_quest/teleport_rotten_blood.lua:1-43.
#[test]
fn rotten_blood_internal_step_and_replay() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("rotten-internal", || {
        super::quest_world_callbacks_fixtures::stateless_scenario(
            "oteryn:quest-callback/rotten-blood-internal",
            Position {
                x: 34003,
                y: 31841,
                floor: -14,
            },
            Position {
                x: 34122,
                y: 31879,
                floor: -14,
            },
        )
    })
}
