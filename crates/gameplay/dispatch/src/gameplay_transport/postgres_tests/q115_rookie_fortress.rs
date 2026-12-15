//! The live STEP round trip and deadline pass use the retained Fortress map.
use super::{TestResult, q115_rookie_fortress_fixtures as fixtures};

#[test]
fn rookie_fortress_step_admits_and_timeout_restores_the_participant_once() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("rookie-fortress-timeout", || {
        let entry = super::quest_world_callbacks_fixtures::callback(fixtures::CALLBACK)?;
        let selector = entry.selector.position.ok_or("Fortress STEP selector")?;
        super::quest_world_callbacks_fixtures::scenario(fixtures::NAME, selector, false)
    })
}
