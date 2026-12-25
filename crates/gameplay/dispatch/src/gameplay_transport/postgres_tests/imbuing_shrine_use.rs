use super::{TestResult, imbuement_fixtures, kill_reward_e2e_fixtures::scenario_thread};

#[test]
fn imbuing_shrine_use_opens_item_picker() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    scenario_thread::run("imbuing-shrine-use", || {
        imbuement_fixtures::world_object_use(true, false)?;
        imbuement_fixtures::world_object_use(true, true)
    })
}

#[test]
fn non_shrine_use_unchanged() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    scenario_thread::run("non-shrine-use", || {
        imbuement_fixtures::world_object_use(false, false)
    })
}
