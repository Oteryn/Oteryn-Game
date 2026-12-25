//! The summit clock admits a second claim at the donor's strict deadline.
use super::{TestResult, kill_reward_e2e_fixtures::scenario_thread, quest_world_callbacks_fixtures};
use oteryn_gameplay_quests::quest::world_callbacks::Position;

#[test]
fn chyllfroest_summit_claim_repeats_only_after_twenty_hours() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    scenario_thread::run("chyllfroest-summit-clock", || {
        quest_world_callbacks_fixtures::scenario(
            "authored-tinder-box#repeat",
            Position { x: 32084, y: 31025, floor: -1 },
            false,
        )
    })
}

#[test]
fn chyllfroest_selected_horn_cracks_then_melts_three_stages_and_grants_mount() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let callbacks = oteryn_gameplay_quests::quest::world_callbacks::load()?;
    let name = "tinder-box/ice-3-20358-crack";
    let trigger = callbacks
        .iter()
        .find(|row| row.key.strip_prefix("oteryn:quest-callback/") == Some(name))
        .and_then(|row| row.selector.position)
        .ok_or("native ice target")?;
    scenario_thread::run("chyllfroest-ice-outcomes", move || {
        quest_world_callbacks_fixtures::scenario(name, trigger, false)
    })
}
