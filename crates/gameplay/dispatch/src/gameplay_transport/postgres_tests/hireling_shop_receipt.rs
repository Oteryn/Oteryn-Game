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
