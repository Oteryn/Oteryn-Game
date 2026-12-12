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
