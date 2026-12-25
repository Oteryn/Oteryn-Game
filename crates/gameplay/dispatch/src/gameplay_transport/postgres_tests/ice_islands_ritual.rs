use super::{TestResult, ice_islands_ritual_fixtures, quest_world_callbacks_fixtures};

#[test]
fn yakchal_selected_starlight_debit_cooldown_and_four_waves() -> TestResult {
    if crate::bestiary_postgres_harness::configured_admin().is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("yakchal-ritual", || {
        let callback = quest_world_callbacks_fixtures::callback(ice_islands_ritual_fixtures::NAME)?;
        let source = callback.selector.native.ok_or("native sarcophagus")?;
        quest_world_callbacks_fixtures::scenario(
            ice_islands_ritual_fixtures::NAME,
            source.position,
            false,
        )
    })
}
