//! Core part of `gameplay_transport::primal_callbacks`, moved unchanged from `oteryn-gameplay-dispatch`.

pub mod deferred;
pub mod normal;

use crate::foundation::ExactActorRef;
use deferred::DeferredCallbacks;
use oteryn_gameplay_encounters::bosses::hazard_primal::primal_menace_think::PrimalMenaceThinkOwner;
use sha2::Digest;

#[derive(Debug)]
pub struct PendingPodStep {
    pub source: crate::durability::creature_source_items::PrimalPodPlayerStep,
    pub actor: ExactActorRef,
    pub session: crate::foundation::GameSessionId,
    pub maximum_health: u32,
    pub hazard: u16,
    pub observed_us: u64,
    pub applied_events: std::sync::atomic::AtomicUsize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PodExecution {
    pub source: [u8; 16],
    pub started_us: u64,
    pub expiry_us: u64,
    pub created: bool,
}

#[derive(Debug, Default)]
pub struct PrimalCallbacks {
    pub owner: std::sync::Arc<tokio::sync::Mutex<PrimalCallbackState>>,
    pub expiries: Vec<crate::durability::creature_source_items::PrimalPodExpiry>,
    pub expiry_attempted: Vec<[u8; 16]>,
    pub pod_executions: Vec<PodExecution>,
    pub normal: Option<std::sync::Arc<normal::PendingNormalPrimal>>,
    pub pod_cells: std::collections::BTreeSet<(i32, i32, i16)>,
    pub steps: Vec<std::sync::Arc<PendingPodStep>>,
    pub pods: Vec<std::sync::Arc<crate::durability::creature_source_items::PrimalPodCallback>>,
}

#[derive(Debug, Default)]
pub struct PrimalCallbackState {
    pub content: Option<[u8; 32]>,
    pub boss: Option<ExactActorRef>,
    pub think: PrimalMenaceThinkOwner,
    pub deferred: DeferredCallbacks,
    pub beasts: Vec<(u64, ExactActorRef)>,
    pub next_id: u64,
}

impl PrimalCallbacks {
    #[cfg(any(test, feature = "test-support"))]
    pub fn source_started_for_test(&self) -> bool {
        self.owner
            .try_lock()
            .is_ok_and(|owner| owner.think.centre().is_some())
    }
    pub fn retained_owner(&self) -> std::sync::Arc<tokio::sync::Mutex<PrimalCallbackState>> {
        std::sync::Arc::clone(&self.owner)
    }
    /// Test DATA only: no constructor, scheduling operation or callback authority.
    #[cfg(any(test, feature = "test-support"))]
    pub fn deferred_original_deadlines_for_test(&self) -> Result<Vec<(u64, u64)>, ()> {
        let owner = self.owner.try_lock().map_err(|_| ())?;
        Ok(owner.deferred.original_deadlines_for_test())
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn pod_execution_deadlines_for_test(&self) -> Vec<([u8; 16], u64, u64, bool)> {
        self.pod_executions
            .iter()
            .map(|execution| {
                (
                    execution.source,
                    execution.started_us,
                    execution.expiry_us,
                    execution.created,
                )
            })
            .collect()
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn queued_pod_expiry_sources_for_test(&self) -> Vec<[u8; 16]> {
        self.expiries
            .iter()
            .map(|expiry| expiry.source_transaction_id)
            .collect()
    }
    pub(super) fn has_pending_step(
        &self,
        actor: ExactActorRef,
        session: crate::foundation::GameSessionId,
    ) -> bool {
        self.normal
            .as_ref()
            .is_some_and(|pending| !pending.source_ready())
            || self
                .steps
                .iter()
                .any(|step| step.actor == actor && step.session == session)
    }
    pub fn has_native_work(&self) -> bool {
        self.normal.is_some()
            || !self.expiries.is_empty()
            || !self.pod_executions.is_empty()
            || !self.pods.is_empty()
            || !self.steps.is_empty()
            || self
                .owner
                .try_lock()
                .map_or(true, |owner| !owner.deferred.0.is_empty())
    }
    pub fn has_native_due(&self, now: u64) -> bool {
        self.normal.is_some()
            || !self.expiries.is_empty()
            || !self.steps.is_empty()
            || self
                .pod_executions
                .iter()
                .any(|execution| execution.created && execution.expiry_us <= now)
            || self.pods.iter().any(|pod| pod.due_us() <= now)
            || self.owner.try_lock().map_or(true, |owner| {
                owner
                    .deferred
                    .next_due()
                    .is_some_and(|due| due.saturating_mul(1_000) <= now)
            })
    }
    pub fn next_due_us(&self) -> Option<u64> {
        if self.normal.is_some() {
            return Some(0);
        }
        self.next_retained_due_us()
    }
    /// Original deadlines for source ordering; a locked owner is unavailable,
    /// while the ordinary scheduler keeps its separate immediate retry hint.
    pub fn next_source_due_time(&self) -> Result<Option<u64>, ()> {
        let owner = self.owner.try_lock().map_err(|_| ())?;
        let deferred = owner
            .deferred
            .original_next_due()
            .map(|due| due.checked_mul(1_000).ok_or(()))
            .transpose()?;
        for expiry in &self.expiries {
            if !self.pod_executions.iter().any(|execution| {
                execution.source == expiry.source_transaction_id && execution.created
            }) {
                return Err(());
            }
        }
        Ok(deferred
            .into_iter()
            .chain(
                self.normal
                    .as_ref()
                    .filter(|pending| !pending.source_ready())
                    .map(|pending| pending.batch().observed_at_us()),
            )
            .chain(self.steps.iter().map(|step| step.observed_us))
            .chain(self.pods.iter().map(|pod| pod.due_us()))
            .chain(
                self.pod_executions
                    .iter()
                    .filter(|execution| execution.created)
                    .map(|execution| execution.expiry_us),
            )
            .min())
    }
    pub fn next_retained_due_us(&self) -> Option<u64> {
        if !self.expiries.is_empty() || !self.steps.is_empty() {
            return Some(0);
        }
        let deferred = match self.owner.try_lock() {
            Ok(owner) => owner
                .deferred
                .next_due()
                .map(|due| due.saturating_mul(1_000)),
            Err(_) => return Some(0),
        };
        deferred
            .into_iter()
            .chain(self.pods.iter().map(|pod| pod.due_us()))
            .chain(
                self.pod_executions
                    .iter()
                    .filter(|execution| execution.created)
                    .map(|execution| execution.expiry_us),
            )
            .min()
    }
}
