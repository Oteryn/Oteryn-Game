//! TRADE-WIRE-1: two independently admitted sessions, real ingress and atomic native writer.
use super::antidup;
use super::player_trade_fixtures::{run_antidup_trade, run_scenario, run_scenario_with_offer_contention, run_scenario_with_read_priority};

#[path = "player_trade/player_trade_78.rs"]
mod player_trade_78;

use super::TestResult;

#[test]
fn player_trade_postgres_observation_closes_trade_with_missing_partner() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::player_trade_fixtures::run_missing_partner()
}

#[test]
fn player_trade_postgres_two_real_sessions_atomic_replay_and_cancellation() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    run_scenario(false)
}
#[test]
fn player_trade_postgres_recipient_capacity_refreshes_after_partner_accepts() -> TestResult {
    run_scenario_with_read_priority(false, false, false, false, true)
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
fn npc_fish_hand_in_refuses_a_live_player_trade_offer() -> TestResult {
    super::player_trade_fixtures::run_quest_hand_in_trade()
}

#[test]
fn suspended_featherweight_refuses_player_trade() -> TestResult {
    super::player_trade_fixtures::run_suspended_capacity()
}


#[test]
fn value_command_guard() -> TestResult {
    antidup::value_command_guard()
}

#[test]
fn player_trade_postgres_accept_rechecks_range_after_admission_lock() -> TestResult {
    super::player_trade_fixtures::run_accept_during_movement()
}

#[test]
fn player_trade_postgres_stale_look_keeps_trade_open_after_movement() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::player_trade_fixtures::run_look_during_movement()
}

#[test]
fn player_trade_postgres_sight_rejects_a_stale_partner_fence() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::player_trade_fixtures::run_sight_with_stale_partner_fence()
}

#[test]
fn player_trade_postgres_recovery_settles_frozen_exchange_after_movement() -> TestResult {
    super::player_trade_fixtures::run_recover_after_movement()
}
