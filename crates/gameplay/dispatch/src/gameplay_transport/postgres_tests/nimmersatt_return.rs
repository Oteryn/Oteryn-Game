//! The exit remains usable after the World occurrence retires.
use super::TestResult;
use oteryn_gameplay_quests::quest::nimmersatt;

#[test]
fn nimmersatt_postgres_return_does_not_require_active_invasion() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("nimmersatt-return", || {
        let exit = nimmersatt::callbacks()?
            .into_iter()
            .find(|callback| callback.key == nimmersatt::RETURN)
            .ok_or("Nimmersatt exit")?;
        super::quest_world_callbacks_fixtures::stateless_scenario(
            "nimmersatt-return",
            exit.selector.position.ok_or("exit position")?,
            exit.teleport.ok_or("exit arrival")?,
        )
    })
}
