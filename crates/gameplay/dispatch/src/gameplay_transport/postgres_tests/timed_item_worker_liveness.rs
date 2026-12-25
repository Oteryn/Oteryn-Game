use super::{
    TestResult, kill_reward_e2e_fixtures::scenario_thread, quest_world_callbacks_fixtures,
};

#[test]
fn timed_item_worker_liveness_removes_unbound_clock_and_executes_due_timer() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    scenario_thread::run("timed-item-worker-liveness", || {
        quest_world_callbacks_fixtures::scenario(
            "l6-tomb-switch-treasure-item-clock-expired-12121",
            oteryn_gameplay_quests::quest::world_callbacks::Position {
                x: 7,
                y: 1,
                floor: -7,
            },
            false,
        )
    })
}
