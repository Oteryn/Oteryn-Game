//! TRADE-WIRE-1: two independently admitted sessions, real ingress and atomic native writer.
use super::player_trade_fixtures::{run_scenario, run_scenario_with_offer_contention, run_scenario_with_read_priority, run_scenario_with_suspended_capacity};

use super::TestResult;

#[test]
fn player_trade_postgres_two_real_sessions_atomic_replay_and_cancellation() -> TestResult {
    run_scenario(false)
}
#[test]
fn player_trade_postgres_recipient_capacity_refreshes_after_partner_accepts() -> TestResult {
    run_scenario_with_read_priority(false, false, false, false, true)
}
#[test]
fn player_trade_postgres_suspended_recipient_capacity_blocks_acceptance() -> TestResult {
    run_scenario_with_suspended_capacity()
}
#[test]
fn player_trade_postgres_offer_waits_for_busy_holder() -> TestResult {
    run_scenario_with_offer_contention(false, true)
}
#[test]
fn player_trade_postgres_counter_look_and_accept_retain_foreground_priority() -> TestResult {
    run_scenario_with_read_priority(false, false, true, false, false)
}

#[test]
fn player_trade_postgres_frozen_nested_contents_wire_inspection_and_swap() -> TestResult {
    run_scenario_with_read_priority(false, false, false, true, false)
}

#[test]
fn player_trade_postgres_accept_rechecks_range_after_admission_lock() -> TestResult {
    super::player_trade_fixtures::run_trade_read_case(
        super::player_trade_fixtures::TradeReadCase::AcceptDuringAdmissionLock,
    )
}

#[test]
fn player_trade_postgres_recovery_settles_frozen_exchange_after_movement() -> TestResult {
    super::player_trade_fixtures::run_trade_read_case(
        super::player_trade_fixtures::TradeReadCase::RecoverAfterMovement,
    )
}
