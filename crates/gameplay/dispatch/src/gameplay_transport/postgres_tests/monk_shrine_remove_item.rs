//! Light Guidance through USE before exercising the Channel's scenery move owner.

use super::TestResult;
use oteryn_gameplay_quests::quest::world_callbacks;

#[test]
fn monk_shrine_departure_resets_appearance_and_preserves_pilgrimage() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("monk-shrine-remove-item", || {
        let guidance = world_callbacks::load()?
            .into_iter()
            .find(|callback| callback.key == "oteryn:quest-callback/monk-guidance")
            .and_then(|callback| callback.selector.position)
            .ok_or("Guidance shrine position")?;
        super::quest_world_callbacks_fixtures::scenario(
            "monk-guidance-remove-item",
            guidance,
            false,
        )
    })?;
    eprintln!(
        "POSTGRES_CASE_COMPLETED monk_shrine_departure_resets_appearance_and_preserves_pilgrimage"
    );
    Ok(())
}
