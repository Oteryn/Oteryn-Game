use super::TestResult;

#[test]
fn a1h_hotkey_equip_carried_lost_ack_checkpoint_postgres() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("a1h-hotkey-carried", || {
        super::a1h_hotkey_equipment_checkpoint_fixtures::scenario(true)
    })
}

#[test]
fn a1h_hotkey_equip_equipment_lost_ack_checkpoint_postgres() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("a1h-hotkey-equipment", || {
        super::a1h_hotkey_equipment_checkpoint_fixtures::scenario(false)
    })
}
