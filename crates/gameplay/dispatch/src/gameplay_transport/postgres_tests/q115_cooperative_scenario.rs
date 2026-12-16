//! Q115 exercises real Smaralda TALK and the shared reset owner.
use super::TestResult;

#[test]
fn q115_smaralda_supplies_require_an_active_occurrence() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::qengine_rewards_fixtures::scenario("qengine-rewards-q115-inactive")
}

#[test]
fn q115_scheduled_occurrence_opens_on_friday_and_closes_at_next_save() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("q115-reset-calendar", || {
        super::world_event_fixtures::scenario_run(2, Some("Q115PirateLighthouse"), false, None)
    })
}
