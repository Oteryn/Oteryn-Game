use super::{TestResult, quest_world_callbacks_fixtures};
use oteryn_gameplay_quests::quest::world_callbacks::Position;

fn calassa(case: &'static str) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run(case, move || {
        let callback = quest_world_callbacks_fixtures::callback("calassa-comb-door")?;
        let source: Position = callback.selector.position.ok_or("Calassa source")?;
        quest_world_callbacks_fixtures::scenario(case, source, false)
    })
}

#[test]
fn calassa_comb_door_opens_then_claims_and_hands_in_comb() -> TestResult {
    calassa("qengine-rewards-calassa-comb-female-journey")
}

#[test]
fn calassa_comb_door_refuses_owned_male_first_addon_at_active_stage() -> TestResult {
    calassa("qengine-rewards-calassa-comb-male-owned")
}
