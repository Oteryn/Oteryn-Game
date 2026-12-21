//! NPC-TRADE-SELLALL-1: command 97 bytes through `serve_admitted`, the composed NPC trade owner
//! and runtime-role PostgreSQL: LOOK writes nothing, SELL_ALL sells every carried stack once.
use super::antidup;
use super::npc_shop_fixtures::{ShopScenario, run_shop_scenario, scenario_for, scenario_with_cut};

#[path = "npc_shop/npc_shop_97.rs"]
mod npc_shop_97;
#[path = "npc_shop/npc_trade_8.rs"]
mod npc_trade_8;

use super::TestResult;

#[test]
fn npc_shop_postgres_real_wire_look_sell_all_replay_and_nothing_left() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(256 << 20)
        .spawn(|| scenario().map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "npc shop PostgreSQL thread panicked")??;
    Ok(())
}

fn scenario() -> TestResult {
    run_shop_scenario(false)
}

#[test]
fn npc_trade_window_postgres_retries_held_receipt_read() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("npc-held-trade", || {
        scenario_for(ShopScenario::HeldTradeWindow)
    })
}

#[test]
fn npc_shop_quotes_remain_available_without_an_item_profile() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(256 << 20)
        .spawn(|| scenario_for(ShopScenario::MissingProfile).map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "npc shop PostgreSQL thread panicked")??;
    Ok(())
}

#[test]
fn npc_shop_postgres_authoritative_side_bounds_and_bulk_quantities() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(256 << 20)
        .spawn(|| scenario_for(ShopScenario::Bulk).map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "bulk NPC trade thread panicked")??;
    Ok(())
}

#[test]
fn npc_shop_postgres_buy_checks_capacity_before_debit_or_split_mints() -> TestResult {
    super::kill_reward_e2e_fixtures::scenario_thread::run("npc-buy-capacity", || {
        if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
            return Ok(());
        }
        scenario_for(ShopScenario::WeightLimit)
    })
}

#[test]
fn npc_shop_postgres_packed_purchase_charges_and_places_nested_stacks() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else { return Ok(()) };
    drop(admin);
    super::kill_reward_e2e_fixtures::scenario_thread::run("npc-packed-buy", || {
        scenario_for(ShopScenario::PackedBuy)
    })
}

#[test]
fn npc_shop_postgres_sell_all_can_include_equipped_items() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else { return Ok(()) };
    drop(admin);
    super::kill_reward_e2e_fixtures::scenario_thread::run("npc-equipped-sale", || {
        scenario_for(ShopScenario::EquippedSale)
    })
}

#[test]
fn npc_sell_all_equipped_keeps_result_through_projection_holder_expiry_postgres() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("npc-equipped-sale-busy", || {
        scenario_for(ShopScenario::EquippedSaleBusy)
    })
}

#[test]
fn npc_shop_postgres_recovers_equipped_sale_after_commit_ack_loss() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("npc-equipped-sale-lost-ack", || {
        scenario_for(ShopScenario::EquippedSaleLostAck)
    })
}

#[test]
fn seasonal_merchant_offers_support_buy_and_look() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("seasonal-shops", || {
        scenario_for(ShopScenario::Seasonal)
    })
}

#[test]
fn suspended_featherweight_refuses_npc_purchase() -> TestResult {
    super::kill_reward_e2e_fixtures::scenario_thread::run("npc-buy-suspended", || {
        scenario_for(ShopScenario::SuspendedCapacity)
    })
}


#[test]
fn value_command_guard() -> TestResult {
    antidup::value_command_guard()
}
