//! On-demand S2 evidence for one fresh admission attempt (OPS-NODE-BOOT-01 D4).
//!
//! The accepted source age is at most five seconds at the authorization
//! boundary, so each attempt fetches the account-security and signing-trust
//! observations it needs and hands them to S2 custody before composition.
//! An acceptance is idempotent by its revision, so nothing is checkpointed
//! before it: after an unknown commit the demand is simply made again.
//! Nothing here interprets the facts: S2 retains them and the composition and
//! commit decide.

#[cfg(test)]
use crate::admission_evidence::{Failure, Response};
#[cfg(test)]
use crate::durability::DurabilityError;
#[cfg(test)]
use crate::durability::native_admission_source::NativeSourceOperation;
#[cfg(test)]
use crate::native_admission_source::SourceError;
use base64::Engine as _;
#[cfg(test)]
use std::sync::Arc;
#[cfg(test)]
use std::time::Duration;
#[cfg(test)]
use tokio::sync::Mutex;

#[cfg(test)]
#[allow(unused_imports)]
use oteryn_gameplay_dispatch_core::gameplay_transport::fresh_evidence::{
    AccountLanes, BindingSubject, PUBLICATION_QUEUE_WAIT, durability_cause, enter_lane,
    outcome_is_ambiguous, response_cause, source_cause,
};

pub use oteryn_gameplay_dispatch_core::gameplay_transport::fresh_evidence::{
    EvidenceUnavailable, FreshEvidenceSource, PublicationBinding,
};

mod shared_trust;

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod tests {
    use super::*;
    use tokio::time::Instant;

    #[test]
    fn publication_binding_round_trips_exactly_and_rejects_extras() {
        let binding = PublicationBinding {
            source_authority: "platform".into(),
            subject: BindingSubject::FreshTrust("key-1".into()),
            source_revision: u64::MAX,
            decision_identity: "decision:1".into(),
            observed_at: 1_700_000_000,
            semantic_facts: br#"{"version":1}"#.to_vec(),
        };
        let encoded = binding.encode();
        assert!(encoded.is_some());
        let encoded = encoded.unwrap_or_default();
        assert_eq!(PublicationBinding::decode(&encoded), Some(binding.clone()));
        let mut extra: serde_json::Value = serde_json::from_slice(&encoded).unwrap_or_default();
        if let Some(object) = extra.as_object_mut() {
            object.insert("x".into(), serde_json::Value::Null);
        }
        let extra = serde_json::to_vec(&extra).unwrap_or_default();
        assert_eq!(PublicationBinding::decode(&extra), None);
        assert_eq!(PublicationBinding::decode(b"not json"), None);
        // Recovery bindings replay as their own Recovery V2 operations and subjects.
        for (subject, operation) in [
            (
                BindingSubject::RecoveryAccount("01934f10-7c00-7000-8000-000000000001".into()),
                NativeSourceOperation::ReadRecoveryAccountSecurityV2,
            ),
            (
                BindingSubject::RecoveryTrust("recovery-1".into()),
                NativeSourceOperation::ReadRecoverySigningTrustV2,
            ),
        ] {
            let binding = PublicationBinding {
                subject,
                ..binding.clone()
            };
            let encoded = binding.encode().unwrap_or_default();
            assert_eq!(PublicationBinding::decode(&encoded), Some(binding.clone()));
            assert_eq!(
                binding
                    .observation()
                    .map(|observation| observation.operation),
                Some(operation)
            );
        }
    }

    #[test]
    fn only_unknown_commit_outcomes_keep_the_slot() {
        assert!(outcome_is_ambiguous(&Err(
            DurabilityError::CommitOutcomeUnknown
        )));
        assert!(outcome_is_ambiguous(&Err(
            DurabilityError::RootPassDeadlineExceeded
        )));
        assert!(!outcome_is_ambiguous(&Ok(())));
        assert!(!outcome_is_ambiguous(&Err(DurabilityError::Unavailable)));
        // A pass that was never issued submitted nothing: definite.
        assert!(!outcome_is_ambiguous(&Err(DurabilityError::RootNotReady)));
    }

    #[test]
    fn failure_reasons_are_fixed_log_tokens() {
        let causes = [
            durability_cause(&DurabilityError::AdmissionGameSessionLedgerExhausted),
            durability_cause(&DurabilityError::Unavailable),
            durability_cause(&DurabilityError::InvalidConfiguration),
            durability_cause(&DurabilityError::RootNotReady),
            durability_cause(&DurabilityError::RootPassDeadlineExceeded),
            durability_cause(&DurabilityError::CommitRejected),
            durability_cause(&DurabilityError::CommitOutcomeUnknown),
            durability_cause(&DurabilityError::RootTaskFailed),
            durability_cause(&DurabilityError::InvalidStoredState),
            source_cause(&SourceError::InvalidDescriptor),
            source_cause(&SourceError::CapacityExceeded),
            source_cause(&SourceError::InvalidInput),
            source_cause(&SourceError::Unauthorized),
            source_cause(&SourceError::Unavailable),
            source_cause(&SourceError::OversizedOk),
            source_cause(&SourceError::Io(std::io::ErrorKind::TimedOut.into())),
            source_cause(&SourceError::Io(std::io::ErrorKind::ConnectionReset.into())),
            response_cause(&Response::Failure(Failure::NotFound)),
            response_cause(&Response::Failure(Failure::Unavailable)),
            response_cause(&Response::Failure(Failure::Unauthorized)),
            response_cause(&Response::Failure(Failure::Unsupported)),
        ];
        for cause in causes {
            assert!(!cause.is_empty());
            assert!(
                cause
                    .bytes()
                    .all(|byte| byte.is_ascii_lowercase() || byte == b'_'),
                "{cause}"
            );
        }
        assert_eq!(
            durability_cause(&DurabilityError::RootPassDeadlineExceeded),
            "pass_deadline"
        );
        assert_eq!(
            durability_cause(&DurabilityError::CommitOutcomeUnknown),
            "commit_unknown"
        );
        assert_eq!(
            source_cause(&SourceError::Io(std::io::ErrorKind::TimedOut.into())),
            "io_timeout"
        );
    }

    #[test]
    fn unavailable_names_its_step_and_cause() {
        let plain = EvidenceUnavailable::durability("checkpoint", &DurabilityError::RootNotReady);
        assert_eq!(plain.to_string(), "step=checkpoint cause=root_unavailable");
        assert!(plain.holder_busy());
        assert!(
            EvidenceUnavailable::durability("pending", &DurabilityError::RootNotReady)
                .holder_busy()
        );
        assert!(
            !EvidenceUnavailable::durability("accept", &DurabilityError::CommitOutcomeUnknown)
                .holder_busy()
        );
        assert!(!EvidenceUnavailable::new("lane", "queue_wait").holder_busy());
    }

    #[test]
    fn one_account_waits_for_itself_and_for_no_other() -> std::io::Result<()> {
        let accounts = AccountLanes::default();
        tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .start_paused(true)
            .build()?
            .block_on(async {
                let first = accounts.enter("a").await;
                assert!(first.is_ok());
                assert!(accounts.enter("b").await.is_ok());
                assert_eq!(
                    accounts.enter("a").await.err(),
                    Some(EvidenceUnavailable::new("lane", "queue_wait"))
                );
                let (second, ()) = tokio::join!(accounts.enter("a"), async {
                    tokio::time::sleep(Duration::from_millis(100)).await;
                    drop(first);
                });
                assert!(second.is_ok());
                drop(second);
                assert!(accounts.enter("c").await.is_ok());
                assert_eq!(accounts.0.lock().map_or(0, |lanes| lanes.len()), 1);
            });
        Ok(())
    }

    #[test]
    fn join_scoped_lane_wait_keeps_the_queue_wait_bound() {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .start_paused(true)
            .build();
        assert!(runtime.is_ok());
        let Ok(runtime) = runtime else {
            return;
        };
        runtime.block_on(async {
            let publication = Arc::new(Mutex::new(()));
            // A later and an already expired join deadline: neither changes the bound.
            for join in [Duration::from_secs(30), Duration::ZERO] {
                let held = publication.clone().lock_owned().await;
                let holder = tokio::spawn(async move {
                    tokio::time::sleep(Duration::from_millis(1_500)).await;
                    drop(held);
                });
                let started = Instant::now();
                let entered = crate::durability::with_holder_deadline(
                    started + join,
                    enter_lane(publication.clone()),
                )
                .await;
                let elapsed = started.elapsed();
                assert_eq!(
                    entered.err(),
                    Some(EvidenceUnavailable::new("lane", "queue_wait")),
                    "a lane held past the queue wait must not be entered"
                );
                assert!(
                    elapsed >= PUBLICATION_QUEUE_WAIT
                        && elapsed <= PUBLICATION_QUEUE_WAIT + Duration::from_millis(1),
                    "lane wait ended at {elapsed:?}"
                );
                assert!(holder.await.is_ok());
            }
        });
    }
}
