use super::{TestResult, kill_reward_e2e_fixtures::scenario_thread, quest_world_callbacks_fixtures};

fn scenario(variant: &str) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let name = format!("galthen-tree#{variant}");
    scenario_thread::run("galthen-tree", move || {
        let callback = quest_world_callbacks_fixtures::callback("galthen-tree")?;
        let source = callback.selector.native.ok_or("tree placement")?;
        quest_world_callbacks_fixtures::scenario(&name, source.position, false)
    })
}

#[test]
fn q115_galthen_tree_transfers_with_nested_reward_and_during_cooldown() -> TestResult {
    scenario("cooldown")
}

#[test]
fn q115_galthen_tree_mint_failure_rolls_back_clock() -> TestResult {
    scenario("full")
}
