use super::*;

/// Diagnostic state only; the lock is never held across an await.
pub(super) struct EntryPhase(std::sync::Mutex<(&'static str, Option<u64>)>);

impl Default for EntryPhase {
    fn default() -> Self {
        Self(std::sync::Mutex::new(("resolve_session", None)))
    }
}

impl EntryPhase {
    pub(super) fn set(&self, phase: &'static str) {
        *self.0.lock().unwrap_or_else(|error| error.into_inner()) = (phase, None);
    }

    pub(super) fn refuse(&self, cause: impl std::fmt::Display) -> FirstEntryOutcome {
        let (phase, _) = *self.0.lock().unwrap_or_else(|error| error.into_inner());
        connection::join_recovery::retain_entry_refusal(phase, cause);
        FirstEntryOutcome::RefusedUnavailable
    }

    pub(super) fn unavailable(&self, cause: impl std::fmt::Display) -> EntryResult {
        (self.refuse(cause), None, None)
    }

    /// Names the Channel-owner step that refused this admission.
    pub(super) fn channel_refused(&self, step: &'static str) -> EntryResult {
        self.set(step);
        (FirstEntryOutcome::RefusedByChannel, None, None)
    }

    #[cfg(test)]
    pub(super) fn name(&self) -> &'static str {
        self.0.lock().unwrap_or_else(|error| error.into_inner()).0
    }

    pub(super) fn set_familiar_login_attempts(&self, attempts: u64) {
        self.0.lock().unwrap_or_else(|error| error.into_inner()).1 = Some(attempts);
    }
}

pub(super) type EntryResult = (
    FirstEntryOutcome,
    Option<CurrentCharacterItemFence>,
    Option<last_position::AdmissionPosition>,
);

pub(super) async fn enter_with_retry(
    budget: &AdmissionRetryBudget<'_>,
    phase: &EntryPhase,
    mut initialize: impl AsyncFnMut() -> EntryResult,
) -> EntryResult {
    let started = tokio::time::Instant::now();
    let mut attempts = 0_u64;
    let mut stale_rounds = 1;
    let (result, holder_refusal) = loop {
        attempts = attempts.saturating_add(1);
        let (result, refusal) =
            crate::durability::observe_holder_checkout_refusal(initialize()).await;
        match result.0 {
            FirstEntryOutcome::RefusedUnavailable
                if result.2.is_none()
                    && budget
                        .retries_unavailable(AdmissionRefusal::Unavailable)
                        .await => {}
            FirstEntryOutcome::RefusedStaleAuthority if stale_rounds < RECONCILE_ATTEMPTS => {
                if connection::join_leaf_wait(
                    std::time::Duration::ZERO,
                    tokio::time::sleep(RECONCILE_BACKOFF),
                )
                .await
                .is_none()
                    || crate::durability::holder_deadline()
                        .is_some_and(|deadline| tokio::time::Instant::now() >= deadline)
                {
                    break (result, refusal);
                }
                stale_rounds += 1;
            }
            _ => break (result, refusal),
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
    record_entry_decision_with_holder(
        outcome,
        phase_attempts.unwrap_or(attempts),
        started.elapsed(),
        phase,
        holder_refusal.filter(|_| result.0 == FirstEntryOutcome::RefusedUnavailable),
    );
    result
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod diagnostic_tests {
    use super::*;

    #[test]
    fn first_entry_decision_reports_unplayable_and_exhausted_retries()
    -> Result<(), Box<dyn std::error::Error>> {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        let mut session_bytes = [1; 16];
        session_bytes[6] = 0x71;
        session_bytes[8] = 0x91;
        let session = GameSessionId::decode(&session_bytes)?;
        let lines = oteryn_error_codes::capture(|| {
            runtime.block_on(async {
                tokio::time::pause();
                for outcome in [
                    FirstEntryOutcome::RefusedByChannel,
                    FirstEntryOutcome::RefusedStaleAuthority,
                    FirstEntryOutcome::RefusedUnavailable,
                ] {
                    let budget = AdmissionRetryBudget::new(&session);
                    let phase = EntryPhase::default();
                    let mut calls = 0_u32;
                    let result = enter_with_retry(&budget, &phase, async || {
                        calls += 1;
                        (outcome, None, None)
                    })
                    .await;
                    assert_eq!(result.0, outcome);
                    if outcome == FirstEntryOutcome::RefusedStaleAuthority {
                        assert_eq!(calls, RECONCILE_ATTEMPTS);
                    }
                    assert!(calls > 0);
                }
            })
        });
        assert_eq!(lines.len(), 3);
        for (line, outcome) in
            lines
                .iter()
                .zip(["unplayable", "retries_exhausted", "retries_exhausted"])
        {
            assert!(line.contains("level=info"), "{line}");
            assert!(line.contains("event=admission_entry_decision"), "{line}");
            assert!(line.contains(&format!("outcome={outcome}")), "{line}");
            assert!(line.contains("phase=resolve_session"), "{line}");
            assert!(line.contains("elapsed_ms="), "{line}");
            assert!(line.contains("attempts="), "{line}");
        }
        assert!(lines[0].contains("attempts=1"));
        assert!(lines[1].contains("attempts=5"));
        Ok(())
    }
}
