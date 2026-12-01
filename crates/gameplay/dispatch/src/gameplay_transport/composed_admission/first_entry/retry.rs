use super::*;
use oteryn_gameplay_dispatch_composedadm::first_entry_retry;
pub(super) use oteryn_gameplay_dispatch_composedadm::first_entry_retry::EntryPhase;
use oteryn_gameplay_dispatch_core::composedadm_seam::FirstEntryRetryBudget;

impl FirstEntryRetryBudget for AdmissionRetryBudget<'_> {
    async fn retry_unavailable(&self) -> bool {
        self.retries_unavailable(AdmissionRefusal::Unavailable)
            .await
    }
}

pub(super) type EntryResult = first_entry_retry::EntryResult<last_position::AdmissionPosition>;

pub(super) async fn enter_with_retry(
    budget: &AdmissionRetryBudget<'_>,
    phase: &EntryPhase,
    initialize: impl AsyncFnMut() -> EntryResult,
) -> EntryResult {
    first_entry_retry::enter_with_retry(
        budget,
        phase,
        RECONCILE_ATTEMPTS,
        RECONCILE_BACKOFF,
        initialize,
        record_entry_decision,
    )
    .await
}

#[cfg(test)]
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
