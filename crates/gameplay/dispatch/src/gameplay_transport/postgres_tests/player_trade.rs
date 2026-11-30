//! TRADE-WIRE-1: two independently admitted sessions, real ingress and atomic native writer.
use super::player_trade_fixtures::{run_scenario, run_scenario_with_offer_contention, run_scenario_with_read_priority};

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
fn player_trade_postgres_unrelated_cancel_preserves_slow_offer() -> TestResult {
    use super::player_trade_fixtures::{TradeReadCase, run_trade_read_case};
    run_trade_read_case(TradeReadCase::UnrelatedCancel)
}

#[test]
fn player_trade_postgres_frozen_receipt_does_not_block_unrelated_command() -> TestResult {
    use super::player_trade_fixtures::{TradeReadCase, run_trade_read_case};
    run_trade_read_case(TradeReadCase::FrozenReceipt)
}


macro_rules! interleaving_case {
    ($test:ident, $case:ident) => {
        #[test]
        fn $test() -> TestResult {
            use super::player_trade_fixtures::{TradeReadCase, run_trade_read_case};
            run_trade_read_case(TradeReadCase::$case)
        }
    };
}

interleaving_case!(player_trade_postgres_offer_rechecks_moved_peer, OfferChanged);
interleaving_case!(player_trade_postgres_offer_rechecks_recipient_backpack, OfferCustodyChanged);
interleaving_case!(player_trade_postgres_counter_rechecks_cancelled_offer, CounterChanged);
interleaving_case!(player_trade_postgres_look_rechecks_cancelled_pair, LookChanged);
interleaving_case!(player_trade_postgres_accept_rechecks_cancelled_pair, AcceptChanged);
interleaving_case!(player_trade_postgres_inspection_rechecks_cancelled_pair, InspectionChanged);
interleaving_case!(player_trade_postgres_observation_rechecks_cancelled_pair, ObservationChanged);
interleaving_case!(player_trade_postgres_settlement_rechecks_moved_peer, SettlementChanged);
interleaving_case!(player_trade_postgres_settlement_rechecks_current_in_range_path, SettlementInRange);
interleaving_case!(player_trade_postgres_refresh_yields_lane_with_open_backpack, OpenBackpackRefresh);
interleaving_case!(player_trade_postgres_recovery_rechecks_moved_peer, RecoveryChanged);
interleaving_case!(player_trade_postgres_inventory_rechecks_delivered_revision, InventoryChanged);

interleaving_case!(player_trade_postgres_open_rechecks_removed_actor, OpenChanged);
interleaving_case!(player_trade_postgres_cancel_rechecks_removed_actor, CancelChanged);

interleaving_case!(player_trade_postgres_cancelled_statement_retries_exchange, SettlementBusy);

interleaving_case!(player_trade_postgres_resume_recovers_unacknowledged_exchange, ResumeReceipt);
