use super::TestResult;

#[test]
fn demon_oak_final_cut_requires_clear_and_persists_victory() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    run("demon-oak/bird/final-cut")
}

#[test]
fn demon_oak_reward_room_allows_only_one_chest() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    run("demon-oak/chest-1002")
}

fn run(name: &'static str) -> TestResult {
    super::kill_reward_e2e_fixtures::scenario_thread::run(name, move || {
        let callback = super::quest_world_callbacks_fixtures::callback(name)?;
        let target = callback.selector.native.ok_or("Oak target")?.position;
        super::quest_world_callbacks_fixtures::scenario(name, target, false)
    })
}
