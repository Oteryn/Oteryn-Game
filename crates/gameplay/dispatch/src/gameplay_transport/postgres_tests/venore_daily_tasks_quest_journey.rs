use super::TestResult;
use oteryn_gameplay_quests::quest::world_callbacks::Position;

#[test]
fn venore_daily_tasks_quest_full_journey() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let started = std::time::Instant::now();
    let result =
        super::kill_reward_e2e_fixtures::scenario_thread::run("venore_daily_tasks_quest", || {
            super::quest_world_callbacks_fixtures::scenario(
                "authored-venore#full-journey",
                Position {
                    x: 33016,
                    y: 32100,
                    floor: -6,
                },
                false,
            )
        });
    eprintln!(
        "POSTGRES_CASE_COMPLETED venore_daily_tasks_quest_full_journey duration={:?} success={}",
        started.elapsed(),
        result.is_ok()
    );
    result
}
