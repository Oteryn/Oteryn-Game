use super::{TestResult, m07_dreamer_riddle_fixtures as riddle};

/// The solved exit goes on with the pillows a stopped attempt already made durable.
#[test]
fn m07_dreamer_riddle_stopped_exit_goes_on_with_what_is_left() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("dreamer-riddle-stopped", || {
        riddle::scenario("exit#solved-stopped")
    })
}
