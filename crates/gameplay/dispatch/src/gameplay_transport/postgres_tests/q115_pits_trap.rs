//! Production native StepIn with the Pits trap's two World floors.
use super::{TestResult, qengine_m03_pits_fixtures};

#[test]
fn q115_pits_trap_step_rolls_back_on_conflict_then_publishes_and_expires_postgres() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    use super::kill_reward_e2e_fixtures::scenario_thread;
    const NAME: &str = qengine_m03_pits_fixtures::TRAP;
    scenario_thread::run(NAME, || {
        let callback = super::quest_world_callbacks_fixtures::callback(NAME)?;
        let trigger = callback
            .selector
            .native
            .ok_or("Pits trap trigger")?
            .position;
        super::quest_world_callbacks_fixtures::scenario(NAME, trigger, false)
    })
}
