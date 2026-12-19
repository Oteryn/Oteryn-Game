//! Finite selected Winterlight route over native island geometry and existing owners.

use super::TestResult;

use oteryn_gameplay_quests::quest::world_callbacks::Position;

#[test]
fn questpc8_winterlight_native_disguise_four_fires_queen_and_base_outfit() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let started = std::time::Instant::now();
    use super::kill_reward_e2e_fixtures::scenario_thread;
    // The full selected route exhausts the default 64 MiB debug stack.
    let result = scenario_thread::run_with_stack(
        "questpc8-winterlight",
        scenario_thread::LARGE_STACK_BYTES,
        || {
            super::quest_world_callbacks_fixtures::scenario(
                "authored-winterlight",
                Position {
                    x: 33745,
                    y: 31061,
                    floor: -8,
                },
                false,
            )
        },
    );
    eprintln!(
        "POSTGRES_CASE_FINISHED questpc8_winterlight_native_route duration={:?} result={result:?}",
        started.elapsed()
    );
    result
}
