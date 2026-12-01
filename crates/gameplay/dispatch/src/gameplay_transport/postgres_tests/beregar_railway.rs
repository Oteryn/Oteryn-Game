//! Beregar's exact gap and tunnel selectors through the normal STEP owner.
use super::{TestResult, quest_world_callbacks_fixtures};
use oteryn_gameplay_quests::quest::world_callbacks::Position;

#[test]
fn beregar_gap_and_tunnel_use_native_step_selectors() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("beregar-railway", || {
        // Crystal's gap and tunnel movement scripts specify these endpoints.
        for (suffix, x, y) in [
            ("the_hidden_city_of_beregar/gap", 32569, 31507),
            ("the_hidden_city_of_beregar/tunnel", 32616, 31514),
        ] {
            let callback = quest_world_callbacks_fixtures::callback(suffix)?;
            quest_world_callbacks_fixtures::stateless_scenario(
                suffix,
                callback.selector.position.ok_or("Beregar entry")?,
                Position { x, y, floor: -9 },
            )?;
        }
        Ok(())
    })
}

const FOUNDATION: &str = "the_hidden_city_of_beregar/bridge-foundation";

#[test]
fn beregar_foundation_debits_materials_only_when_scene_can_publish() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("beregar-foundation", || {
        let callback = quest_world_callbacks_fixtures::callback(FOUNDATION)?;
        quest_world_callbacks_fixtures::scenario(
            FOUNDATION,
            callback.selector.position.ok_or("bridge placement")?,
            false,
        )
    })
}
