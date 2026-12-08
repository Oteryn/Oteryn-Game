//! Durable Depot and Market Inbox custody through the composed gameplay connection.

use super::TestResult;
use super::e2e_dep_wire_fixture::{Case, timed};

#[test]
fn depot_deposit_lost_commit_replays_once() -> TestResult {
    timed(
        "depot_deposit_lost_commit_replays_once",
        Case::LostAck { deposit: true },
    )
}

#[test]
fn depot_withdraw_lost_commit_replays_once() -> TestResult {
    timed(
        "depot_withdraw_lost_commit_replays_once",
        Case::LostAck { deposit: false },
    )
}

#[test]
fn market_delivery_picked_up_once_after_scope_restart() -> TestResult {
    timed(
        "market_delivery_picked_up_once_after_scope_restart",
        Case::MarketRestart,
    )
}
