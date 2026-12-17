//! Compiled PostgreSQL cases stall only the targeted conversion's post-COMMIT response.
use crate::durability::DurabilityError;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use tokio::sync::Notify;

#[derive(Default)]
pub(in crate::gameplay_transport) struct CommitFault {
    command: AtomicU64,
    rollback: AtomicBool,
    reached: Notify,
    release: Notify,
}

tokio::task_local! {
    static FAULT: std::sync::Arc<CommitFault>;
}

impl CommitFault {
    pub(in crate::gameplay_transport) fn arm(&self, command: u64) {
        self.command.store(command, Ordering::Relaxed);
    }

    pub(in crate::gameplay_transport) fn arm_rollback(&self, command: u64) {
        self.rollback.store(true, Ordering::Relaxed);
        self.arm(command);
    }

    pub(in crate::gameplay_transport) async fn reached(
        &self,
    ) -> Result<(), tokio::time::error::Elapsed> {
        tokio::time::timeout(std::time::Duration::from_secs(10), self.reached.notified()).await
    }

    pub(in crate::gameplay_transport) fn release(&self) {
        self.release.notify_one();
    }

    pub(in crate::gameplay_transport) async fn scope<F: Future>(
        self: &std::sync::Arc<Self>,
        future: F,
    ) -> F::Output {
        FAULT.scope(self.clone(), future).await
    }
}

pub(in crate::gameplay_transport) async fn observe<T>(
    command: u64,
    conversion: impl Future<Output = Result<T, DurabilityError>>,
) -> Result<T, DurabilityError> {
    let fault = FAULT
        .try_with(|fault| {
            fault
                .command
                .compare_exchange(command, 0, Ordering::Relaxed, Ordering::Relaxed)
                .ok()
                .map(|_| fault.clone())
        })
        .ok()
        .flatten();
    let Some(fault) = fault else {
        return conversion.await;
    };
    if fault.rollback.swap(false, Ordering::Relaxed) {
        let armed = std::sync::Arc::new(AtomicBool::new(true));
        let result = crate::durability::with_commit_transport_loss(armed.clone(), conversion).await;
        if !armed.load(Ordering::Relaxed) {
            fault.reached.notify_one();
        }
        return result;
    }
    let (result, committed) = crate::durability::with_stalled_commit_response(conversion).await;
    if committed {
        fault.reached.notify_one();
        fault.release.notified().await;
    }
    result
}
