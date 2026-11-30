//! Dispatch coverage for the pinned Drowned Library bookcase.
use super::{TestResult, liquid_black_seashell_fixtures as fixtures};

#[test]
fn liquid_black_seashell_consumes_the_selected_key_and_commits_one_draw() -> TestResult {
    run(false)
}

#[test]
fn liquid_black_seashell_lost_ack_reuses_the_committed_draw() -> TestResult {
    run(true)
}

fn run(lost_ack: bool) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run(fixtures::NAME, move || {
        let name = if lost_ack {
            "liquid-black-seashell#lost-ack"
        } else {
            fixtures::NAME
        };
        super::quest_world_callbacks_fixtures::scenario(name, fixtures::SHELL, false)
    })
}
