//! Ring the carried bell on the retained lake and enter through ordinary STEP.
use super::TestResult;
use oteryn_gameplay_quests::quest::world_callbacks::Position;

#[test]
fn cursed_crystal_carried_bell_opens_shared_expiring_step_in_postgres() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("cursed-crystal-vortex", || {
        // Adjacent open shallow-water cells in the retained B3 lake.
        super::quest_world_callbacks_fixtures::scenario(
            "cursed-crystal-vortex",
            Position {
                x: 31961,
                y: 32937,
                floor: -9,
            },
            false,
        )
    })
}
