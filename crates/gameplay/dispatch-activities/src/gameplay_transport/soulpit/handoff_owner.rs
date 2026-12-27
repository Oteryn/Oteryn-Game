//! The production adapter uses the same native reservation and durable group owner
//! as other activities. It cannot allocate an Instance or clone Channel authority.

use crate::durability::DurabilityError;
use crate::durability::activity_handoff::ActivityRefusal;
use crate::gameplay_transport::host::{ActivitiesHost, ActivitiesOwner};
use crate::gameplay_transport::soulpit::outcome;
use oteryn_gameplay_dispatch_core::gameplay_transport::connection::{AdmissionRefusal, UseOutcome};
use oteryn_gameplay_dispatch_core::gameplay_transport::native_activity::NativeActivityOutcome;
use oteryn_gameplay_dispatch_core::gameplay_transport::{AdmissionOwners, AdmissionRetryBudget};
use oteryn_protocol_oteryn::world_object::UseDisposition;
use std::ops::Deref;

// Holder unavailability means the pass failed at checkout. Other failures,
// including lost current authority and unknown commits, retain their fail-closed path.
pub fn classify_read(error: DurabilityError) -> AdmissionRefusal {
    match error {
        error if error.is_holder_unavailable() => AdmissionRefusal::Unavailable,
        _ => AdmissionRefusal::Rejected,
    }
}

pub async fn read_with_budget<T>(
    retry: &AdmissionRetryBudget<'_>,
    mut read: impl AsyncFnMut() -> Result<T, DurabilityError>,
) -> Result<T, ActivityRefusal> {
    retry
        .retry_unavailable(async || read().await.map_err(classify_read))
        .await
        .map_err(|refusal| match refusal {
            AdmissionRefusal::Unavailable => ActivityRefusal::Busy,
            _ => ActivityRefusal::AuthorityRejected,
        })
}

pub const READ_RETRY_MICROS: u64 = 10_000;

pub fn read_retry_deadline(now: u64, prior: Option<u64>) -> Option<u64> {
    let retry = now.saturating_add(READ_RETRY_MICROS);
    Some(prior.map_or(retry, |prior| prior.min(retry)))
}

pub async fn lock_owner_cycle<'a>(
    transitions: &'a tokio::sync::Mutex<()>,
    lower_bound: u64,
    clock: impl FnOnce() -> u64,
) -> (tokio::sync::MutexGuard<'a, ()>, u64) {
    let cycle = transitions.lock().await;
    let now = lower_bound.max(clock());
    (cycle, now)
}

pub enum SoulpitWake {
    Scheduled(Option<u64>),
    DiscoveryBusy {
        room_due: Option<u64>,
        refused_at: u64,
    },
}

impl SoulpitWake {
    pub fn scheduled_due(&self) -> Option<u64> {
        match *self {
            Self::Scheduled(due) => due,
            Self::DiscoveryBusy {
                room_due,
                refused_at,
            } => read_retry_deadline(refused_at, room_due),
        }
    }
}

impl<'a, 'f, 's, H> ActivitiesOwner<'_, 'a, 'f, 's, H>
where
    H: ActivitiesHost<'a> + Deref<Target = AdmissionOwners<'a, 'f, 's>>,
{
    #[allow(clippy::result_unit_err)]
    pub fn soulpit_result(&self, result: NativeActivityOutcome) -> Result<Option<UseOutcome>, ()> {
        match result {
            NativeActivityOutcome::Committed(commit) => {
                self.publish_activity_commit(&commit)?;
                Ok(Some(outcome(UseDisposition::Committed)))
            }
            NativeActivityOutcome::Refused(_) => Ok(Some(outcome(UseDisposition::Rejected))),
        }
    }
}
