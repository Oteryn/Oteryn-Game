//! Poll each live Instance's existing autonomous owners alongside the shared
//! handoff/deadline pass. SQL in one pass never stops another room's native AI.
use super::ComposedFreshAdmission;
use oteryn_foundation::CancellationToken;
#[cfg(test)]
pub(super) use oteryn_gameplay_dispatch_activities::gameplay_transport::activity_cycles::ACTIVITY_DURABLE_SCAN_CADENCE;
#[cfg(test)]
pub(super) use oteryn_gameplay_dispatch_activities::gameplay_transport::activity_cycles::ActivityDurableScan;

impl ComposedFreshAdmission<'_, '_, '_> {
    /// The source cycles of one scope and, for as long as they run, the swings its combat
    /// ticks could not make. A swing waits as an owner of its own, not as background work.
    pub(super) async fn run_scope_owner_cycles(&self, shutdown: &CancellationToken) {
        let _ = super::first(
            Box::pin(self.run_source_owner_cycles(shutdown)),
            Box::pin(self.run_starved_swings()),
        )
        .await;
    }

    pub(super) async fn run_activity_owner_cycles(&self, shutdown: &CancellationToken) {
        self.activities().run_activity_owner_cycles(shutdown).await;
    }
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod durable_scan_tests {
    use super::{ACTIVITY_DURABLE_SCAN_CADENCE, ActivityDurableScan};
    use std::time::Duration;

    #[test]
    fn heartbeats_run_the_durable_scan_once_per_cadence() {
        let start = tokio::time::Instant::now();
        let mut scan = ActivityDurableScan::new(start);
        // Two seconds of 50 ms heartbeats, as `run_activity_owner_cycles` polls.
        let runs = (0..40_u32)
            .filter(|tick| scan.due(start + Duration::from_millis(50) * *tick))
            .count();
        assert_eq!(runs, 2);
        assert!(scan.due(start + ACTIVITY_DURABLE_SCAN_CADENCE * 2));
    }

    #[test]
    fn the_first_heartbeat_scans() {
        let start = tokio::time::Instant::now();
        let mut scan = ActivityDurableScan::new(start);
        assert!(scan.due(start));
        assert!(!scan.due(start + Duration::from_millis(50)));
    }
}
