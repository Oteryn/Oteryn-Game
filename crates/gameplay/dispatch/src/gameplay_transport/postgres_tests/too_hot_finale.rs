//! Brainstealer admission, phase progression and the durable NPC hand-in.
use super::TestResult;
use super::too_hot_finale_fixtures::{NAME, START};

#[test]
fn too_hot_finale_shield_gate_two_ward_waves_and_unique_casket() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run(NAME, || {
        super::quest_world_callbacks_fixtures::scenario(NAME, START, false)
    })
}
