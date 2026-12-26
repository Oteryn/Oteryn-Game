//! A native Rat kill with the background save on.
use super::TestResult;
use super::kill_reward_e2e_fixtures::{
    scenario_thread, scenario_with_kill_before_logout, scenario_with_listed_kill,
    scenario_with_lost_kill, scenario_with_tool_on_unsaved_corpse,
};

fn run(name: &'static str, scenario: fn() -> TestResult) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    scenario_thread::run(name, scenario)
}

#[test]
fn the_corpse_of_a_kill_is_shown_before_it_is_saved_postgres() -> TestResult {
    run("kill-corpse-from-memory", scenario_with_listed_kill)
}

#[test]
fn a_kill_is_lost_whole_when_the_process_ends_before_its_save_postgres() -> TestResult {
    run("kill-lost-from-memory", scenario_with_lost_kill)
}

#[test]
fn a_session_ends_only_after_the_save_of_its_kill_postgres() -> TestResult {
    run("kill-before-logout", scenario_with_kill_before_logout)
}

#[test]
fn a_tool_on_a_corpse_whose_save_is_slow_is_tried_again_postgres() -> TestResult {
    run(
        "tool-on-unsaved-corpse",
        scenario_with_tool_on_unsaved_corpse,
    )
}
