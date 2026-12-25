use super::{
    TestResult, quest_world_callbacks_fixtures as fixture, what_a_foolish_quest_fixtures::BASKET,
};

#[test]
fn foolish_basket_native_use_mints_once_and_expires_exact_creature() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let callback = fixture::callback(BASKET)?;
    let position = callback.selector.native.ok_or("basket location")?.position;
    super::kill_reward_e2e_fixtures::scenario_thread::run("foolish-basket", move || {
        fixture::scenario(BASKET, position, false)
    })
}

#[test]
fn foolish_bozo_consumes_cloth_and_grants_jester_outfit_and_final_addon() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let callback = fixture::callback(BASKET)?;
    let position = callback.selector.native.ok_or("basket location")?.position;
    super::kill_reward_e2e_fixtures::scenario_thread::run("foolish-bozo", move || {
        fixture::scenario("foolish-cat-basket#bozo", position, false)
    })
}
