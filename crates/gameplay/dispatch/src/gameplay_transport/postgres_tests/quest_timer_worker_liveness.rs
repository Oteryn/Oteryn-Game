use super::{
    TestResult, kill_reward_e2e_fixtures::scenario_thread, quest_world_callbacks_fixtures,
};

#[test]
fn quest_timer_worker_liveness_parks_refused_timer_and_commits_successor() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    scenario_thread::run("quest-timer-worker-liveness", || {
        quest_world_callbacks_fixtures::scenario(
            "l6-tomb-switch-treasure-liveness-expired-12121",
            oteryn_gameplay_quests::quest::world_callbacks::Position {
                x: 7,
                y: 1,
                floor: -7,
            },
            false,
        )
    })
}
