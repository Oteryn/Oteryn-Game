//! BPBUY: the negotiated command-8 option buys enough 20-slot backpacks atomically.
use super::npc_shop_fixtures::{ShopScenario, scenario_for};
use super::TestResult;

#[test]
fn npc_buy_25_nonstackable_in_backpacks_creates_two_and_charges_both() -> TestResult {
    super::kill_reward_e2e_fixtures::scenario_thread::run("npc-buy-two-backpacks", || {
        if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
            return Ok(());
        }
        scenario_for(ShopScenario::PackedBuy)
    })
}

#[test]
fn npc_buy_in_backpacks_insufficient_money_refuses_without_writes() -> TestResult {
    super::kill_reward_e2e_fixtures::scenario_thread::run("npc-buy-backpacks-no-money", || {
        if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
            return Ok(());
        }
        scenario_for(ShopScenario::PackedBuyInsufficientFunds)
    })
}
