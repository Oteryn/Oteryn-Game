//! Poll each live Instance's existing autonomous owners alongside the shared
//! handoff/deadline pass. SQL in one pass never stops another room's native AI.

use crate::gameplay_transport::host::{ActivitiesHost, ActivitiesOwner};
use oteryn_foundation::CancellationToken;
use oteryn_gameplay_dispatch_core::gameplay_transport::activity_runtime::ScopeKey;
use oteryn_gameplay_dispatch_core::gameplay_transport::{AdmissionOwners, first};
use std::future::{Future, poll_fn};
use std::ops::Deref;
use std::pin::{Pin, pin};
use std::sync::Arc;
use std::task::Poll;

pub type ActivityCycleFuture<'a> = Pin<Box<dyn Future<Output = ()> + 'a>>;

pub type ActivityCycleJob<'a> = (ScopeKey, Arc<CancellationToken>, ActivityCycleFuture<'a>);

pub type ActivityRecoveryJob<'a> = (Vec<u8>, ActivityCycleFuture<'a>);

/// Interval between the lifecycle's ownerless database traversals (NBHOG-1).
pub const ACTIVITY_DURABLE_SCAN_CADENCE: std::time::Duration = std::time::Duration::from_secs(1);

/// The heartbeat polls rooms every 50 ms; the departed-recovery and due-room traversals lock every
/// admission relation, so they run at most once per [`ACTIVITY_DURABLE_SCAN_CADENCE`], the first
/// heartbeat included.
pub struct ActivityDurableScan {
    pub next: tokio::time::Instant,
}

impl ActivityDurableScan {
    pub const fn new(now: tokio::time::Instant) -> Self {
        Self { next: now }
    }

    pub fn due(&mut self, now: tokio::time::Instant) -> bool {
        if now < self.next {
            return false;
        }
        self.next = now + ACTIVITY_DURABLE_SCAN_CADENCE;
        true
    }
}

impl<'a, 'f, 's, H> ActivitiesOwner<'_, 'a, 'f, 's, H>
where
    H: ActivitiesHost<'a> + Deref<Target = AdmissionOwners<'a, 'f, 's>>,
{
    pub async fn run_activity_owner_cycles(&self, shutdown: &CancellationToken) {
        let mut jobs: Vec<ActivityCycleJob<'_>> = Vec::new();
        let mut recoveries: Vec<ActivityRecoveryJob<'_>> = Vec::new();
        let mut durable_scan = ActivityDurableScan::new(tokio::time::Instant::now());
        loop {
            let owners = self.activity_runtimes.activity_owners().unwrap_or_default();
            for (key, stop, _) in &jobs {
                if shutdown.is_cancelled()
                    || owners.iter().any(|owner| {
                        ScopeKey::new(owner.scope, owner.generation) == *key
                            && owner.states.kill_source_owner.stop_requested()
                    })
                    || !owners
                        .iter()
                        .any(|owner| ScopeKey::new(owner.scope, owner.generation) == *key)
                {
                    stop.cancel();
                }
            }
            if !shutdown.is_cancelled() {
                for (key, pending) in self.abandoned_activity_recoveries() {
                    if recoveries.iter().any(|(present, _)| *present == key) {
                        continue;
                    }
                    let task = Box::pin(async move {
                        let _ = first(
                            self.reconcile_abandoned_activity_recovery(pending),
                            shutdown.cancelled(),
                        )
                        .await;
                    });
                    recoveries.push((key, task));
                }
                for owner in owners {
                    let key = ScopeKey::new(owner.scope, owner.generation);
                    if jobs.iter().any(|(existing, _, _)| *existing == key) {
                        continue;
                    }
                    // Discovery must not block polling existing rooms while a
                    // different handoff temporarily owns its native mutex.
                    let inhabited = owner.runtime.try_lock().is_ok_and(|runtime| {
                        runtime
                            .activity_participant_sessions()
                            .is_ok_and(|sessions| !sessions.is_empty())
                    });
                    if !inhabited {
                        continue;
                    }
                    if !owner.states.kill_source_owner.start() {
                        continue;
                    }
                    let view = self.host.runtime_view(&owner);
                    let stop = Arc::new(CancellationToken::new());
                    let running = Arc::clone(&stop);
                    // Each method retains its existing clocks/deadlines. The
                    // heartbeat below only discovers newly occupied scopes.
                    let task = Box::pin(async move {
                        let _ = first(
                            first(
                                Box::pin(view.run_scope_owner_cycles(&running)),
                                Box::pin(view.keep_ground_read()),
                            ),
                            view.states.kill_source_owner.cancelled(),
                        )
                        .await;
                        // The cycle has stopped before the join acknowledgement;
                        // a terminal snapshot cannot race it.
                        view.states.kill_source_owner.complete();
                    });
                    jobs.push((key, stop, task));
                }
            }
            let mut pass = pin!(async {
                let scan = durable_scan.due(tokio::time::Instant::now());
                let start = self.background_start("activity-cadence", 2);
                for index in (start..2).chain(0..start) {
                    let _ = self
                        .background_turn("activity-cadence", index + 1, async {
                            if index == 0 {
                                self.activity_lifecycle_pass_with(scan).await
                            } else {
                                self.host.publish_activity_raid_presence().await
                            }
                        })
                        .await;
                }
                tokio::time::sleep(std::time::Duration::from_millis(50)).await;
            });
            let mut stopping = pin!(shutdown.cancelled());
            let mut stopped = shutdown.is_cancelled();
            let mut pass_done = false;
            poll_fn(|context| {
                // `cancelled()` panics if polled again after it completed, and this pass keeps
                // polling while stopped jobs drain.
                if !stopped && stopping.as_mut().poll(context).is_ready() {
                    stopped = true;
                }
                if stopped {
                    for (_, stop, _) in &jobs {
                        stop.cancel();
                    }
                }
                jobs.retain_mut(|(_, _, job)| job.as_mut().poll(context).is_pending());
                recoveries.retain_mut(|(_, job)| job.as_mut().poll(context).is_pending());
                if !pass_done && pass.as_mut().poll(context).is_ready() {
                    pass_done = true;
                }
                if pass_done && (!stopped || (jobs.is_empty() && recoveries.is_empty())) {
                    Poll::Ready(())
                } else {
                    Poll::Pending
                }
            })
            .await;
            if stopped {
                return;
            }
        }
    }
}
