//! One character earns every chosen quest transition through the native callers.
use super::qh_authored_cases_fixtures::{TOP_OF_THE_CITY, TOP_OF_THE_CITY_CRATE};
use super::{TestResult, kill_reward_e2e_fixtures, quest_world_callbacks_fixtures};

#[test]
fn top_of_the_city_earns_the_final_reward_once() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    kill_reward_e2e_fixtures::scenario_thread::run_with_stack(
        "top_of_the_city_earns_the_final_reward_once",
        256 << 20,
        || {
            quest_world_callbacks_fixtures::scenario(
                &format!("{TOP_OF_THE_CITY}#journey"),
                TOP_OF_THE_CITY_CRATE,
                false,
            )
        },
    )
}
