use super::TestResult;
use super::kill_reward_e2e_fixtures::scenario_thread;
use super::quest_world_callbacks_fixtures::{callback, literal_uses};

const PORTAL: &str = "batch3/bigfoot_burden/gnomebase-18";

#[test]
fn bigfoot_gnomebase_portal_transfers_with_progress() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    scenario_thread::run("gnomebase-portal-admitted", || {
        let portal = callback(PORTAL)?;
        let [gate] = portal.storage.as_slice() else {
            return Err("expected one QuestLine guard".into());
        };
        let minimum = gate.minimum;
        literal_uses::exercise(portal, 15320, 3, Some(minimum), true)
    })
}

#[test]
fn bigfoot_gnomebase_portal_refuses_without_progress() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    scenario_thread::run("gnomebase-portal-refused", || {
        literal_uses::exercise(callback(PORTAL)?, 15320, 3, None, false)
    })
}

#[test]
fn primal_ordeal_cart_returns_player() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    scenario_thread::run("primal-ordeal-return-cart", || {
        literal_uses::exercise(callback("primal-ordeal-wagon-33661-32976-15")?, 7132, 2, None, false)
    })
}
