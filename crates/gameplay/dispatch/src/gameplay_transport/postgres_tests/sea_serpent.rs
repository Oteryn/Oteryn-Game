//! PostgreSQL coverage of the fenced telescope receipt and both live dive predicates.
use super::TestResult;

#[test]
fn sea_serpent_telescope_receipt_replays_and_refuses_a_stale_lease() -> TestResult {
    run("sea-serpent-telescope")
}

#[test]
fn sea_serpent_both_dives_check_access_and_the_live_head_slot() -> TestResult {
    run("sea-serpent-dive-north")?;
    run("sea-serpent-dive-south")
}

fn run(name: &'static str) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    if let Some(dive) = super::retained_dive_fixtures::dive(name) {
        return super::retained_dive_fixtures::run(name, dive);
    }
    let callback = super::quest_world_callbacks_fixtures::callback(name)?;
    let trigger = callback
        .selector
        .native
        .as_ref()
        .ok_or("Sea Serpent source tile")?
        .position;
    super::kill_reward_e2e_fixtures::scenario_thread::run(name, move || {
        super::quest_world_callbacks_fixtures::scenario(name, trigger, false)
    })
}
