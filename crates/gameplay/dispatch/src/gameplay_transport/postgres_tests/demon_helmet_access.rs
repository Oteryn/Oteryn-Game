use super::{
    TestResult, demon_helmet_access_fixtures as access, kill_reward_e2e_fixtures::scenario_thread,
    quest_world_callbacks_fixtures::scenario,
};

#[test]
fn demon_helmet_lever_opens_retires_and_recreates_traversable_portal() -> TestResult {
    run(access::LEVER)
}

#[test]
fn demon_helmet_two_player_pads_open_walls_and_step_out_restores_them() -> TestResult {
    run(access::PADS)
}

fn run(name: &'static str) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    scenario_thread::run(name, move || scenario(name, access::source(name)?, false))?;
    eprintln!("POSTGRES_CASE_COMPLETED {name}");
    Ok(())
}
