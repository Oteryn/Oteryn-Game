//! Core part of `gameplay_transport::resume`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::AdmissionRetryBudget;
use super::connection::AdmissionRefusal;
use super::game_reconnect_key::GameReconnectKey;
use super::game_reconnect_key::ProofSession;
use super::world_required_capabilities::AuthenticatedSessionCapabilities;
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::foundation::CompleteFastReconnectBindingV1;
use crate::foundation::CompleteReconnectCurrentV1;
use crate::foundation::CompleteReconnectDurabilityOperationV1;
use crate::foundation::CompleteReconnectOutcomeV1;
use crate::foundation::CompleteReconnectRequestKindV1;
use crate::foundation::CompleteReconnectSourceV1;
use crate::foundation::Fnd04EvidenceError;
use crate::foundation::FoundationProtocolError as Error;
use crate::foundation::ReconnectDurabilityErrorV1;
use crate::foundation::ReconnectIdentityV1;
use crate::foundation::fnd04_verifier::Fnd04EvidenceAuthority;
use crate::foundation::fnd04_verifier::Fnd04EvidenceScope;
use crate::foundation::fnd04_verifier::RecoveryAccountSecurityObservationV2;
use crate::foundation::fnd04_verifier::RecoveryDurabilityEvidenceSourceV2;
use crate::foundation::fnd04_verifier::RecoverySigningTrustObservationV2;
use crate::foundation::fnd04_verifier::recovery_source_sealed;
use crate::gameplay_transport::AdmissionOwners;
use std::sync::Arc;
use std::sync::Mutex;

// Scoped to the polled resume future, so concurrent tests cannot share a barrier.
#[cfg(any(test, feature = "test-support"))]
#[derive(Default)]
pub struct PrepareTestBarrier {
    pub ready: tokio::sync::Notify,
    pub delay: bool,
    pub pause_before_house_placement: bool,
    pub pause_after_house_commit: bool,
    pub pause_before_prepare: bool,
    pub entered: tokio::sync::Notify,
    pub preparing: tokio::sync::Notify,
    pub release: tokio::sync::Notify,
    pub readback: bool,
    pub committed: tokio::sync::Notify,
    pub readback_release: tokio::sync::Notify,
}

#[cfg(any(test, feature = "test-support"))]
tokio::task_local! {
    pub static PREPARE_TEST_BARRIER: Arc<PrepareTestBarrier>;
    pub static PRE_RESTORE_TEST_BARRIER: Arc<(tokio::sync::Notify, tokio::sync::Notify)>;
    pub static COMMIT_CAPABILITY_TEST_HOOK: Arc<dyn Fn() -> bool + Send + Sync>;
    pub static LOSS_READ_TEST_BARRIER: Arc<(tokio::sync::Notify, tokio::sync::Notify)>;
}

/// The owning reconnect source: current facts resolved once by the owner before the decision,
/// with the Recovery V2 observations the credential was just verified against. The durable
/// adapter independently rebinds session, loss, claims, runtime guard and budget and
/// revalidates the credential against the registered floors it locks.
pub struct ChannelResumeSource {
    pub current: Mutex<CompleteReconnectCurrentV1>,
    pub credential: ResumeSourceCredential,
}

pub enum ResumeSourceCredential {
    Recovery(Box<PlatformRecoverySource>),
    Fast(Box<FastSource>),
}

pub struct PlatformRecoverySource {
    pub signing: RecoverySigningTrustObservationV2,
    pub security: RecoveryAccountSecurityObservationV2,
}

pub struct FastSource {
    pub key: Arc<GameReconnectKey>,
    pub session: ProofSession,
    pub minimum_generation: u64,
    pub material: Box<[u8]>,
    pub binding: CompleteFastReconnectBindingV1,
    pub account_id: String,
}

impl Fnd04EvidenceAuthority for FastSource {
    fn signing_key(
        &self,
        _: Fnd04EvidenceScope,
        _: &str,
        _: i64,
    ) -> Result<[u8; 32], Fnd04EvidenceError> {
        // Game proof verification uses the configured Game key, independent of Platform trust.
        Err(Fnd04EvidenceError::UnavailableOrStale)
    }

    fn account_minimum_generation(
        &self,
        scope: Fnd04EvidenceScope,
        account: &str,
        _: i64,
    ) -> Result<u64, Fnd04EvidenceError> {
        if scope == Fnd04EvidenceScope::ExistingActorRecovery && account == self.account_id {
            return Ok(self.minimum_generation);
        }
        Err(Fnd04EvidenceError::UnavailableOrStale)
    }
}

impl recovery_source_sealed::Sealed for ChannelResumeSource {}

impl RecoveryDurabilityEvidenceSourceV2 for ChannelResumeSource {
    fn signing_trust(
        &self,
        key_id: &str,
        _now: i64,
    ) -> Result<RecoverySigningTrustObservationV2, Fnd04EvidenceError> {
        match &self.credential {
            ResumeSourceCredential::Recovery(source) if key_id == source.signing.key_id => {
                Ok(source.signing.clone())
            }
            _ => Err(Fnd04EvidenceError::UnavailableOrStale),
        }
    }
    fn account_security(
        &self,
        account_id: &str,
        _now: i64,
    ) -> Result<RecoveryAccountSecurityObservationV2, Fnd04EvidenceError> {
        match &self.credential {
            ResumeSourceCredential::Recovery(source)
                if account_id == source.security.account_id =>
            {
                Ok(source.security.clone())
            }
            _ => Err(Fnd04EvidenceError::UnavailableOrStale),
        }
    }
}

impl CompleteReconnectSourceV1 for ChannelResumeSource {
    fn resolve_reconnect(
        &self,
        _identity: &ReconnectIdentityV1,
        _now: i64,
    ) -> Result<CompleteReconnectCurrentV1, ReconnectDurabilityErrorV1> {
        self.current
            .lock()
            .map(|current| current.clone())
            .map_err(|_| ReconnectDurabilityErrorV1::StaleAuthority)
    }
    fn recovery_v1_authority(&self) -> Option<&dyn Fnd04EvidenceAuthority> {
        match &self.credential {
            ResumeSourceCredential::Fast(source) => Some(source.as_ref()),
            ResumeSourceCredential::Recovery(_) => None,
        }
    }

    fn verify_fast_reconnect(
        &self,
        identity: &ReconnectIdentityV1,
        now: i64,
    ) -> Result<CompleteFastReconnectBindingV1, ReconnectDurabilityErrorV1> {
        let ResumeSourceCredential::Fast(source) = &self.credential else {
            return Err(ReconnectDurabilityErrorV1::StaleAuthority);
        };
        if source.account_id != identity.account_id()
            || !source.key.is_current()
            || source
                .key
                .verify(&source.material, source.session, now)
                .is_none()
        {
            return Err(ReconnectDurabilityErrorV1::StaleAuthority);
        }
        let mut binding = source.binding.clone();
        binding.verified_at = now;
        Ok(binding)
    }

    fn fast_reconnect_signer_is_current(&self, binding: &CompleteFastReconnectBindingV1) -> bool {
        let ResumeSourceCredential::Fast(source) = &self.credential else {
            return false;
        };
        binding
            .compatibility
            .proof_trust_evidence()
            .source_revision()
            == source.key.key_id()
            && source.key.is_current()
    }

    fn recovery_v2_source(&self) -> Option<&dyn RecoveryDurabilityEvidenceSourceV2> {
        Some(self)
    }
}

/// A resume read that could not decide refuses as `Unavailable`, as it did before NBRESUME:
/// a storage error must not turn a reconnectable session into a permanent rejection. The
/// caller retries it in place within the shared admission budget.
pub fn resume_read_refusal(_error: crate::durability::DurabilityError) -> AdmissionRefusal {
    AdmissionRefusal::Unavailable
}

impl AdmissionOwners<'_, '_, '_> {
    /// One PREPARE or COMMIT through the durable adapter; an unproven outcome is reconciled
    /// from the immutable receipts, never decided twice. The reconciliation read is retried
    /// on a busy holder under `retry`. A pass that found the holder busy was never issued: once
    /// the receipts prove it absent, it is applied again under `retry` (NODEBOOT-1). An issued
    /// pass that left no receipt is final, as before.
    pub async fn decide(
        &self,
        retry: &AdmissionRetryBudget<'_>,
        store: &FreshAdmissionStore,
        request: Arc<crate::foundation::CompleteReconnectRequestV1>,
        source: Arc<ChannelResumeSource>,
        operation: &CompleteReconnectDurabilityOperationV1,
        capabilities: &AuthenticatedSessionCapabilities,
    ) -> Result<CompleteReconnectOutcomeV1, AdmissionRefusal> {
        let check = capabilities.current_check();
        #[cfg(any(test, feature = "test-support"))]
        let check = if request.kind() == CompleteReconnectRequestKindV1::Commit
            && let Ok(hook) = COMMIT_CAPABILITY_TEST_HOOK.try_with(Arc::clone)
        {
            Arc::new(move |scope, generation, revision: &str| {
                check(scope, generation, revision) && hook()
            })
        } else {
            check
        };
        loop {
            let unissued = match store
                .clone()
                .with_security_revocation_freshness(self.states.security_revocation_stream_enabled)
                .with_connection_source(self.states.connection_source())
                .apply_registered_complete_reconnect(
                    self.holder,
                    request.clone(),
                    source.clone(),
                    check.clone(),
                )
                .await
            {
                Ok(CompleteReconnectOutcomeV1::Ambiguous) => false,
                Err(error) => error.is_holder_unavailable(),
                Ok(outcome) => return Ok(outcome),
            };
            let reconciled = retry
                .retry_unavailable(async || {
                    store
                        .reconcile_complete_reconnect(operation)
                        .await
                        .map_err(resume_read_refusal)
                })
                .await?;
            match reconciled {
                Some(completion) => return Ok(completion.outcome),
                None if !unissued => {
                    return Err(fast_or(
                        request.kind() == CompleteReconnectRequestKindV1::Commit
                            && matches!(source.credential, ResumeSourceCredential::Fast(_)),
                        Error::ReconnectReconciliationUnavailable,
                        AdmissionRefusal::Rejected,
                    ));
                }
                None => {
                    if !retry
                        .retries_unavailable(AdmissionRefusal::Unavailable)
                        .await
                    {
                        return Err(AdmissionRefusal::Unavailable);
                    }
                }
            }
        }
    }
}

pub fn fast_or(fast: bool, code: Error, fallback: AdmissionRefusal) -> AdmissionRefusal {
    if fast {
        AdmissionRefusal::Classified(code)
    } else {
        fallback
    }
}
