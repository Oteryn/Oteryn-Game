//! Make Believe dialogue through the production NPC and Quest owners.
use super::TestResult;
use oteryn_gameplay_quests::quest::world_callbacks::Position;

#[test]
fn make_believe_wayland_briefing_records_progress_without_title_postgres() -> TestResult {
    run("questpc7-eligibility-make-believe-high")
}

#[test]
fn make_believe_wayland_refuses_underlevel_acceptance_postgres() -> TestResult {
    run("questpc7-eligibility-make-believe-low")
}

fn run(name: &'static str) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run(name, || {
        super::quest_world_callbacks_fixtures::scenario(
            name,
            Position {
                x: 33294,
                y: 31677,
                floor: -15,
            },
            false,
        )
    })
}
