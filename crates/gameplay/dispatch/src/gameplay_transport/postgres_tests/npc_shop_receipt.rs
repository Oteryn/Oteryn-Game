use super::TestResult;
use super::npc_shop_fixtures::{ShopScenario, scenario_for};

#[test]
fn npc_shop_receipt_recovers_a_sale_without_reopening_the_shop() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(256 << 20)
        .spawn(|| {
            scenario_for(ShopScenario::ReceiptQuery)
                .and_then(|()| scenario_for(ShopScenario::Sell))
                .map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "NPC shop receipt thread panicked")??;
    Ok(())
}
