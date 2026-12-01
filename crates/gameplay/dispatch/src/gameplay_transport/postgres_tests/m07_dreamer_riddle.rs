use super::{TestResult, m07_dreamer_riddle_fixtures as riddle};

#[test]
fn m07_dreamer_riddle_row_and_column_move_real_roots_and_release_plates() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("dreamer-riddle-rotation", || {
        riddle::scenario("row-1-press")?;
        riddle::scenario("column-1-press")
    })
}

#[test]
fn m07_dreamer_riddle_unsolved_exit_returns_the_player() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("dreamer-riddle-refusal", || {
        riddle::scenario("exit")
    })
}

#[test]
fn m07_dreamer_riddle_solved_exit_teleports_and_shuffles_real_roots() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("dreamer-riddle-solved", || {
        riddle::scenario("exit#solved")
    })
}

#[test]
fn m07_dreamer_riddle_exit_recovers_the_arrival_after_lost_commit_ack() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("dreamer-riddle-recovery", || {
        riddle::scenario("exit#recover")
    })
}
