//! Rotem Valos, reusable map USE, and the guild report through live dispatch.
use super::TestResult;

#[test]
fn cartography_rotem_valos_requires_native_map_admission_and_accepts_full_survey() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    use super::cartography_101_fixtures::{NAME, landmarks};
    let start = landmarks()?
        .next()
        .and_then(|callback| callback.selector.position)
        .ok_or("first Cartography landmark")?;
    super::kill_reward_e2e_fixtures::scenario_thread::run(NAME, move || {
        super::quest_world_callbacks_fixtures::scenario(NAME, start, false)
    })
}
