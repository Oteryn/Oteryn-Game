use super::TestResult;
use oteryn_gameplay_quests::quest::world_callbacks;

#[test]
fn hero_shared_trial_native_use_and_step_require_distinct_powered_machines() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let legacy_entry = world_callbacks::load()
        .map_err(super::fixture::debug)?
        .into_iter()
        .find(|row| row.key == "oteryn:quest-callback/questpc7-hero-entry")
        .and_then(|row| row.selector.position)
        .ok_or("Hero investigation entry")?;
    super::kill_reward_e2e_fixtures::scenario_thread::run("hero-shared-trial", move || {
        super::quest_world_callbacks_fixtures::scenario("questpc7-hero-shared", legacy_entry, false)
    })
}
