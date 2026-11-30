//! Exercise ordinary native deaths and the plain Use authority on separate ground corpses.
use super::TestResult;
use oteryn_gameplay_quests::quest::world_callbacks;

#[test]
fn isle_of_evil_native_corpse_use_claims_once_and_advances_on_sixth() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run(super::isle_of_evil_corpse_claims_fixtures::NAME, || {
        let entry = world_callbacks::load()?.into_iter()
            .find(|callback| callback.key.ends_with("/isle-of-evil-upper-teleport"))
            .and_then(|callback| callback.selector.position).ok_or("upper island entry")?;
        super::quest_world_callbacks_fixtures::scenario(super::isle_of_evil_corpse_claims_fixtures::NAME, entry, false)
    })
}
