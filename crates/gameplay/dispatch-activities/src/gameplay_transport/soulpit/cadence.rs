//! Soulpit uses the existing world owner, independently of connected player loops.

use crate::gameplay_transport::host::{ActivitiesHost, ActivitiesOwner};
use crate::gameplay_transport::soulpit::handoff_owner::{
    NativeSoulpitOwner as _, READ_RETRY_MICROS, SoulpitOwnerPassFailure, SoulpitWake,
    lock_owner_cycle,
};
use oteryn_foundation::CancellationToken;
use oteryn_gameplay_dispatch_core::gameplay_transport::AdmissionOwners;
use oteryn_gameplay_dispatch_core::gameplay_transport::world_respawns::stopping_first;
use oteryn_gameplay_monster_ai::monster_owner_cycle::respawn_job::RespawnExit;
use std::ops::Deref;
use std::time::Duration;
use tokio::time::Instant;

pub const OWNER_PASS_RETRY_WINDOW: Duration = Duration::from_millis(500);

pub const OWNER_PASS_BACKOFF: Duration = Duration::from_micros(READ_RETRY_MICROS);

pub async fn wait_for_discovery_retry<F: Future<Output = ()>>(
    deadline: Instant,
    ready: impl Fn() -> bool,
    holder_returned: impl Fn() -> F,
) {
    loop {
        let now = Instant::now();
        if now >= deadline {
            return;
        }
        let latest = (now + Duration::from_micros(READ_RETRY_MICROS)).min(deadline);
        // Subscribe before sampling readiness so a return on either side of
        // the subscription is visible to this retry.
        let returned = holder_returned();
        if ready() {
            return;
        }
        let _ = tokio::time::timeout_at(latest, returned).await;
    }
}

pub async fn wait_for_wake<F: Future<Output = ()>>(
    wake: SoulpitWake,
    global_due: u64,
    now_micros: u64,
    ready: impl Fn() -> bool,
    holder_returned: impl Fn() -> F,
) {
    let due = wake
        .scheduled_due()
        .map_or(global_due, |due| due.min(global_due));
    let deadline = Instant::now() + Duration::from_micros(due.saturating_sub(now_micros));
    if matches!(wake, SoulpitWake::DiscoveryBusy { .. }) {
        // Readiness is a hint. The next pass still has to obtain its own grant.
        wait_for_discovery_retry(deadline, ready, holder_returned).await;
    } else {
        tokio::time::sleep_until(deadline).await;
    }
}

impl<'a, 'f, 's, H> ActivitiesOwner<'_, 'a, 'f, 's, H>
where
    H: ActivitiesHost<'a> + Deref<Target = AdmissionOwners<'a, 'f, 's>>,
{
    pub async fn run_soulpits(&self, shutdown: &CancellationToken) -> RespawnExit {
        // Crystal's global encounter tick is independent of addEvent's exact deadlines.
        let mut global_due = self.owner_now().get().saturating_add(1_000_000);
        let mut global_tick = false;
        let mut retry_deadline = None;
        let mut holder_retry =
            crate::durability::activity_handoff::soulpit::SoulpitHolderRetry::new("world_owner");
        loop {
            let now = self.owner_now().get();
            if now >= global_due {
                global_tick = true;
                global_due = now.saturating_add(1_000_000);
            }
            let wake = if let Some(owner) = self.states.boss_activity_handoff.get() {
                let Some((cycle, locked_at)) = stopping_first(
                    lock_owner_cycle(&self.activity_runtimes.soulpit_transitions, now, || {
                        self.owner_now().get()
                    }),
                    shutdown,
                )
                .await
                else {
                    return RespawnExit::Shutdown;
                };
                if retry_deadline.is_some_and(|deadline| Instant::now() >= deadline) {
                    drop(cycle);
                    retry_deadline = None;
                    SoulpitWake::Scheduled(Some(locked_at.saturating_add(READ_RETRY_MICROS)))
                } else {
                    // The retry deadline gates starting a pass. Once started, await the
                    // durable result so a commit can finish and be published.
                    let result = owner
                        .drive_soulpit_locked(
                            self,
                            locked_at,
                            global_tick,
                            cycle,
                            &mut holder_retry,
                        )
                        .await;
                    if shutdown.is_cancelled() {
                        return RespawnExit::Shutdown;
                    }
                    match result {
                        Ok(wake) => {
                            retry_deadline = None;
                            global_tick = false;
                            wake
                        }
                        Err(mut failure) => {
                            let deadline = *retry_deadline
                                .get_or_insert_with(|| Instant::now() + OWNER_PASS_RETRY_WINDOW);
                            if stopping_first(failure.observe_assignment(self), shutdown)
                                .await
                                .is_none()
                            {
                                return RespawnExit::Shutdown;
                            }
                            if !failure.transient() {
                                log_owner_pass_failure(&failure);
                                return self.retire_soulpit_owner("owner_pass_failed").await;
                            }
                            if Instant::now() + OWNER_PASS_BACKOFF >= deadline {
                                retry_deadline = None;
                            }
                            let now = self.owner_now().get();
                            if failure.holder_busy() {
                                SoulpitWake::DiscoveryBusy {
                                    room_due: None,
                                    refused_at: now,
                                }
                            } else {
                                SoulpitWake::Scheduled(Some(now.saturating_add(READ_RETRY_MICROS)))
                            }
                        }
                    }
                }
            } else {
                global_tick = false;
                SoulpitWake::Scheduled(None)
            };
            if wake.scheduled_due().is_some_and(|due| due <= now) {
                return self.retire_soulpit_owner("deadline_not_advancing").await;
            }
            // Crystal 201189f data/scripts/globalevents/encounters.lua:12. The activity
            // owner also wakes exactly for the separate four-second spawn and ten-minute
            // kick events; only global ticks may clear a wave after its 4.5-second gate.
            let idle = wait_for_wake(
                wake,
                global_due,
                self.owner_now().get(),
                || self.root.background_holder_ready(),
                || self.root.holder_return_notification(),
            );
            if stopping_first(idle, shutdown).await.is_none() {
                return RespawnExit::Shutdown;
            }
        }
    }
}

pub fn log_owner_pass_failure(failure: &SoulpitOwnerPassFailure) {
    let actual_generation = failure
        .actual_generation
        .map_or_else(|| "unknown".into(), |value| value.to_string());
    let actual_node = failure.actual_node.map_or_else(
        || "unknown".into(),
        |value| sqlx::types::Uuid::from_bytes(*value.as_bytes()).to_string(),
    );
    oteryn_gameplay_dispatch_core::gameplay_transport::operator_event(&format!(
        "event=soulpit_owner_pass_failed step={} transient={} expected_generation={} actual_generation={actual_generation} actual_node={actual_node} error={}",
        failure.step,
        failure.transient(),
        failure.expected_generation,
        failure.error_token(),
    ));
}
