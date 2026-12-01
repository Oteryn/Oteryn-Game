use super::TestResult;
use super::player_trade_fixtures::{CapacityCase, run_capacity_interleaving};

#[test]
fn capacity_refresh_waiting_in_postgres_allows_same_channel_pickup() -> TestResult {
    run_capacity_interleaving(CapacityCase::ConcurrentPickup)
}

#[test]
fn capacity_refresh_discards_snapshot_after_clock_revision_changes() -> TestResult {
    run_capacity_interleaving(CapacityCase::ConcurrentClockChange)
}

#[test]
fn capacity_refresh_skips_runtime_contention_before_and_after_storage() -> TestResult {
    run_capacity_interleaving(CapacityCase::ContendedRuntime)
}
