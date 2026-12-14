//! Spectulus’s source hand-in reaches the live Talk and fenced quest owners.
use super::TestResult;
use super::sea_of_light_fixtures::START;

const CASE: &str = "sea-of-light";
#[test]
fn sea_of_light_live_hand_in_commits_custody_timer_and_xp_once() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run(CASE, || {
        super::quest_world_callbacks_fixtures::scenario(CASE, START, false)
    })
}
