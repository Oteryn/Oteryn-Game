//! BPBUY: the negotiated command-8 option buys enough 20-slot backpacks atomically.
use super::TestResult;
use super::npc_shop_fixtures::{ShopScenario, scenario_for};

#[test]
fn packed_fluid_and_full_charge_quotes_buy_one_and_refuse_two() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run(
        "npc-packed-subtypes",
        || scenario_for(ShopScenario::PackedSubtypes),
    )
}

#[test]
fn npc_buy_25_nonstackable_in_backpacks_creates_two_and_charges_both() -> TestResult {
    super::kill_reward_e2e_fixtures::scenario_thread::run("npc-buy-two-backpacks", || {
        if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
            return Ok(());
        }
        scenario_for(ShopScenario::PackedBuyMultiple)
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

#[test]
fn npc_buy_in_backpacks_insufficient_capacity_refuses_without_writes() -> TestResult {
    super::kill_reward_e2e_fixtures::scenario_thread::run("npc-buy-backpacks-no-capacity", || {
        if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
            return Ok(());
        }
        scenario_for(ShopScenario::PackedBuyInsufficientCapacity)
    })
}

#[test]
fn npc_buy_without_shop_options_keeps_the_rejected_wire_bytes() -> TestResult {
    super::kill_reward_e2e_fixtures::scenario_thread::run("npc-buy-legacy-refusal", || {
        if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
            return Ok(());
        }
        scenario_for(ShopScenario::PackedBuyLegacy)
    })
}

#[test]
fn npc_buy_in_backpacks_with_589_only_keeps_both_refusal_bytes() -> TestResult {
    super::kill_reward_e2e_fixtures::scenario_thread::run("npc-buy-cap-589", || {
        if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
            return Ok(());
        }
        scenario_for(ShopScenario::PackedBuyOptionsOnlyFunds)?;
        scenario_for(ShopScenario::PackedBuyOptionsOnlyCapacity)
    })
}

#[test]
fn npc_buy_in_backpacks_reconciles_a_timed_out_commit_response() -> TestResult {
    super::kill_reward_e2e_fixtures::scenario_thread::run("npc-buy-commit-timeout", || {
        if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
            return Ok(());
        }
        scenario_for(ShopScenario::PackedBuyCommitTimeout)
    })
}

#[test]
fn npc_buy_in_backpacks_holder_busy_is_a_sequenced_refusal() -> TestResult {
    super::kill_reward_e2e_fixtures::scenario_thread::run("npc-buy-holder-busy", || {
        if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
            return Ok(());
        }
        scenario_for(ShopScenario::PackedBuyHolderBusy)
    })
}

#[test]
fn packed_buy_accepts_the_full_quote_with_coins_or_bank_payment() -> TestResult {
    super::kill_reward_e2e_fixtures::scenario_thread::run("npc-buy-quoted-maximum", || {
        if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
            return Ok(());
        }
        scenario_for(ShopScenario::PackedBuyMaximum)?;
        scenario_for(ShopScenario::PackedBuyMaximumBank)?;
        scenario_for(ShopScenario::PackedBuyMaximumChange)
    })
}

#[test]
fn packed_buy_of_the_full_quote_recovers_after_post_commit_ack_loss() -> TestResult {
    super::kill_reward_e2e_fixtures::scenario_thread::run("npc-buy-post-commit-ack-loss", || {
        if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
            return Ok(());
        }
        scenario_for(ShopScenario::PackedBuyMaximumLostAck)
    })
}
