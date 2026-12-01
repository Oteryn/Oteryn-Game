use oteryn_gameplay_dispatch_core::{
    CurrentCharacterItemFence, composedadm_seam::FirstEntryRetryBudget,
    connection::FirstEntryOutcome,
};
use std::time::Duration;

/// Diagnostic state only; the lock is never held across an await.
pub struct EntryPhase(std::sync::Mutex<(&'static str, Option<u64>)>);

impl Default for EntryPhase {
    fn default() -> Self {
        Self(std::sync::Mutex::new(("resolve_session", None)))
    }
}

impl EntryPhase {
    pub fn set(&self, phase: &'static str) {
        *self.0.lock().unwrap_or_else(|error| error.into_inner()) = (phase, None);
    }

    pub fn set_familiar_login_attempts(&self, attempts: u64) {
        self.0.lock().unwrap_or_else(|error| error.into_inner()).1 = Some(attempts);
    }
}

pub type EntryResult<P> = (
    FirstEntryOutcome,
    Option<CurrentCharacterItemFence>,
    Option<P>,
);

pub async fn enter_with_retry<P>(
    budget: &impl FirstEntryRetryBudget,
    phase: &EntryPhase,
    attempts_limit: u32,
    backoff: Duration,
    mut initialize: impl AsyncFnMut() -> EntryResult<P>,
    record_entry_decision: impl FnOnce(&str, u64, Duration, &str),
) -> EntryResult<P> {
    let started = tokio::time::Instant::now();
    let mut attempts = 0_u64;
    let mut stale_rounds = 1;
    let result = loop {
        attempts = attempts.saturating_add(1);
        let result = initialize().await;
        match result.0 {
            FirstEntryOutcome::RefusedUnavailable
                if result.2.is_none() && budget.retry_unavailable().await => {}
            FirstEntryOutcome::RefusedStaleAuthority if stale_rounds < attempts_limit => {
                stale_rounds += 1;
                tokio::time::sleep(backoff).await;
            }
            _ => break result,
        }
    };
    let outcome = match result.0 {
        FirstEntryOutcome::Positioned | FirstEntryOutcome::Reconciled => "playable",
        FirstEntryOutcome::RefusedUnavailable | FirstEntryOutcome::RefusedStaleAuthority => {
            "retries_exhausted"
        }
        _ => "unplayable",
    };
    let (phase, phase_attempts) = *phase.0.lock().unwrap_or_else(|error| error.into_inner());
    record_entry_decision(
        outcome,
        phase_attempts.unwrap_or(attempts),
        started.elapsed(),
        phase,
    );
    result
}
