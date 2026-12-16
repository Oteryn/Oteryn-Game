//! Shipped Lions Rock ritual and fountain scenarios through the world-object wire path.
use super::{
    TestResult,
    q115_lions_rock_fixtures::{NAME, source},
};

fn run(name: &'static str) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run(name, move || {
        super::quest_world_callbacks_fixtures::scenario(name, source()?.position, false)
    })
}

#[test]
fn lions_rock_ritual_fountain_mint_clock_and_replay_postgres() -> TestResult {
    run(NAME)
}

#[test]
fn lions_rock_full_pack_preserves_fountain_and_quest_clock_postgres() -> TestResult {
    run("lions-rock/ritual#full")
}
