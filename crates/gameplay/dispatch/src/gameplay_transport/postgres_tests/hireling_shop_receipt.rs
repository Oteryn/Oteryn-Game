use super::TestResult;
use super::hireling_lifecycle_fixtures::{Case, run_case};

#[test]
fn hireling_shop_receipt_maximum_sell_all_replies() -> TestResult {
    run_case(Case::MaximumSellAll)
}

#[test]
fn hireling_shop_receipt_routes_in_house_without_hireling_capability() -> TestResult {
    run_case(Case::ShopReceipt)
}

#[test]
fn hireling_shop_buy_checks_weight_at_exact_capacity() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    run_case(Case::BuyWeight)
}

#[test]
fn hireling_shop_buy_uses_trader_stack() {
    use super::hireling_lifecycle_fixtures::scenario_stack;
    use super::kill_reward_e2e_fixtures::scenario_thread::LARGE_STACK_BYTES;

    assert_eq!(scenario_stack(Case::Trader), LARGE_STACK_BYTES);
    assert_eq!(scenario_stack(Case::BuyWeight), LARGE_STACK_BYTES);
}
