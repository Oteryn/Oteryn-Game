//! Q16: fresh authentication restores a saved House through the original native
//! handoff. The resulting acknowledgement is a new immutable admission result;
//! its separate current-position projection continues through native movement.
use super::super::house_query::host::{AdmissionRefusal, FreshAdmissionAttempt};
use super::*;
#[cfg(test)]
use crate::durability::DurabilityError;
use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::foundation::{ExactActorRef, GameSessionState};
#[cfg(test)]
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_house::gameplay_transport::house_transfer::admission::{SAVED_HOUSE_JOIN_BARRIER, SavedHouseJoinBarrier, SavedHouseJoinPause};
#[path = "admission/source.rs"]
mod source;
#[path = "admission/source_progression.rs"]
mod source_progression;
#[path = "admission/unpublished.rs"]
mod unpublished;

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(in crate::gameplay_transport) async fn restore_fresh_house(
        &self,
        attempt: FreshAdmissionAttempt<'_>,
        actor: ExactActorRef,
        account: [u8; 16],
        request: &crate::foundation::fresh_admission_durability::FreshAdmissionCommitRequestV1,
    ) -> Result<Option<AdmittedSession>, AdmissionRefusal> {
        self.house()
            .restore_fresh_house(attempt, actor, account, request)
            .await
    }
}

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(in crate::gameplay_transport) async fn refused_fresh_house_source(
        &self,
        attempt: FreshAdmissionAttempt<'_>,
        actor: ExactActorRef,
        account: [u8; 16],
    ) -> Option<AdmittedSession> {
        self.house()
            .refused_fresh_house_source(attempt, actor, account)
            .await
    }
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod input_guard_tests {
    use crate::durability::DurabilityError;
    use crate::foundation::GameSessionId;
    use crate::gameplay_transport::{
        AdmissionRetryBudget, COMMAND_HOLDER_WINDOW, RECONCILE_BACKOFF,
    };
    use std::cell::Cell;

    #[tokio::test(start_paused = true)]
    async fn input_guard_preserves_unknown_commit_if_its_retry_expires()
    -> Result<(), Box<dyn std::error::Error>> {
        let session =
            GameSessionId::decode(&[1, 2, 3, 4, 5, 6, 0x70, 8, 0x80, 10, 11, 12, 13, 14, 15, 16])?;
        for recovered in [false, true] {
            let budget = AdmissionRetryBudget {
                deadline: tokio::time::Instant::now() + COMMAND_HOLDER_WINDOW,
                backoff: RECONCILE_BACKOFF,
                ..AdmissionRetryBudget::new(&session)
            };
            let mut attempts = 0;
            let result = budget
                .retry_input_guard(async || {
                    attempts += 1;
                    if attempts == 1 {
                        Err(DurabilityError::CommitOutcomeUnknown)
                    } else if recovered {
                        Ok(())
                    } else {
                        Err(DurabilityError::RootNotReady)
                    }
                })
                .await;
            assert!(attempts > 1);
            if recovered {
                result?;
            } else {
                assert!(matches!(result, Err(DurabilityError::CommitOutcomeUnknown)));
            }
        }
        Ok(())
    }

    #[tokio::test(start_paused = true)]
    async fn house_transfer_input_guard_retries_only_holder_failures_within_budget()
    -> Result<(), Box<dyn std::error::Error>> {
        let session =
            GameSessionId::decode(&[1, 2, 3, 4, 5, 6, 0x70, 8, 0x80, 10, 11, 12, 13, 14, 15, 16])?;
        for failure in [
            (|| DurabilityError::RootNotReady) as fn() -> DurabilityError,
            || DurabilityError::RootPassDeadlineExceeded,
            || DurabilityError::Unavailable,
            || DurabilityError::CommitOutcomeUnknown,
        ] {
            let started = tokio::time::Instant::now();
            let budget = AdmissionRetryBudget {
                deadline: started + COMMAND_HOLDER_WINDOW,
                backoff: RECONCILE_BACKOFF,
                ..AdmissionRetryBudget::new(&session)
            };
            let attempts = Cell::new(0);
            let error = budget
                .retry_command_guard::<()>(async || {
                    attempts.set(attempts.get() + 1);
                    Err(failure())
                })
                .await
                .err()
                .ok_or("guard unexpectedly accepted")?;
            assert_eq!(
                std::mem::discriminant(&error),
                std::mem::discriminant(&failure())
            );
            if matches!(
                error,
                DurabilityError::RootNotReady | DurabilityError::RootPassDeadlineExceeded
            ) {
                assert!(attempts.get() > 1);
                assert!(started.elapsed() >= COMMAND_HOLDER_WINDOW - RECONCILE_BACKOFF);
                assert!(started.elapsed() < COMMAND_HOLDER_WINDOW);
            } else {
                assert_eq!(attempts.get(), 1);
                assert!(started.elapsed().is_zero());
            }
        }
        Ok(())
    }
}
