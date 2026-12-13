use super::TestResult;

#[test]
fn last_creep_standing_settles_round_and_claims_ring_and_box_once_postgres() -> TestResult {
    scenario("qengine-rewards-m23-last-creep-competition")
}

#[test]
fn last_creep_standing_expired_round_refuses_ring_and_box_postgres() -> TestResult {
    scenario("qengine-rewards-m23-last-creep-expired")
}

fn scenario(name: &'static str) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("q115-last-creep", move || {
        super::quest_world_callbacks_fixtures::scenario(
            name,
            oteryn_gameplay_quests::quest::last_creep_native::document()?.start,
            false,
        )
    })
}
