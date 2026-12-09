use super::TestResult;
use super::npc_shop_fixtures::{ShopScenario, scenario_with_cut};

#[test]
fn f_w05c_rashid_sale_interrupted_before_commit_leaves_no_payment_on_relogin() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("w05c-rashid-sale", || {
        // The shop fixture waits for the real writer to block on the PostgreSQL
        // trade table, terminates that backend, then checks the durable totals
        // before and after admitting a new session.
        scenario_with_cut(ShopScenario::Rashid, Some(true))
    })?;
    eprintln!(
        "POSTGRES_CASE_COMPLETED f_w05c_rashid_sale_interrupted_before_commit_leaves_no_payment_on_relogin"
    );
    Ok(())
}
