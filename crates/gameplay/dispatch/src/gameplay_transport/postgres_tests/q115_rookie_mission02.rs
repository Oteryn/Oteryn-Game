//! Rookie Guard mission 02 through Vascalir's dialogue and the barn stone pile.
use super::TestResult;
use super::q115_rookie_mission02_fixtures as fixtures;

fn scenario(case: &'static str) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run(case, move || {
        let callback = super::quest_world_callbacks_fixtures::callback(fixtures::NAME)?;
        let position = callback
            .selector
            .native
            .ok_or("Rookie pile selector")?
            .position;
        super::quest_world_callbacks_fixtures::scenario(
            &format!("{}#{case}", fixtures::NAME),
            position,
            false,
        )
    })
}

#[test]
fn q115_rookie_mission02_accepts_yes_after_the_offer() -> TestResult {
    scenario("opening")
}

#[test]
fn q115_rookie_mission02_accepts_yes_to_open_the_offer() -> TestResult {
    scenario("opening_yes")
}

#[test]
fn q115_rookie_mission02_level_six_cannot_open_or_confirm() -> TestResult {
    scenario("level")
}

#[test]
fn q115_rookie_mission02_report_requires_yes() -> TestResult {
    scenario("report")
}

#[test]
fn q115_rookie_mission02_pile_use_mints_a_carried_stone() -> TestResult {
    scenario("pile")
}

#[test]
fn q115_rookie_mission02_waits_for_revision_without_holding_the_spell_lane() -> TestResult {
    scenario("revision_wait")
}

#[test]
fn q115_rookie_mission02_snapshot_wait_leaves_channel_runtime_free() -> TestResult {
    scenario("snapshot_wait")
}
