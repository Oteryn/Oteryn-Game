//! Native paid scene USE and durable portable Ground output.
use super::{TestResult, nightmare_document_levers_fixtures, quest_world_callbacks_fixtures};

#[test]
fn nightmare_lever_burns_offering_mints_portable_document_and_resets_postgres() -> TestResult {
    if crate::bestiary_postgres_harness::configured_admin().is_none() {
        return Ok(());
    }
    let name = nightmare_document_levers_fixtures::NIGHTMARE_DOCUMENT;
    let callback = quest_world_callbacks_fixtures::callback(name)?;
    let position = callback
        .selector
        .native
        .ok_or("Nightmare lever source")?
        .position;
    super::kill_reward_e2e_fixtures::scenario_thread::run(name, move || {
        quest_world_callbacks_fixtures::scenario(name, position, false)
    })
}
