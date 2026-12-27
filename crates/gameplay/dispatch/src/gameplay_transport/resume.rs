//! FND-04B §20 same-session reauthenticated recovery of a lost GameSession, composed from
//! the real owners (#822 stage 2, PR 5b).
//!
//! A `ClientResume` names a GameSession this Channel lost control of and carries a Platform
//! `oteryn-reauth-recovery-v1` credential. The owner refreshes the Recovery V2 evidence into
//! S2 custody and verifies the credential against the registered floors. It then drives the
//! complete-reconnect PREPARE and COMMIT through the durable adapter, which revalidates the
//! credential against the same floors fenced in its deciding transaction. Only a durably
//! committed switch restores control of the still-present actor and returns the resumed
//! session. A refused or unproven PREPARE is withdrawn, never left to strand the session.

use super::committed_reply::committed_reply_payload;
use super::connection::fast_reconnect_exchange;
use super::connection::join_recovery::{self, JoinAction};
use super::connection::{
    AdmissionRefusal, AdmittedSession, ControllerBinding, FreshAdmissionAuthority,
    GraceExpiryResult, ResumeAttempt,
};
use super::game_reconnect_key::{GameReconnectKey, ProofSession, VerifiedGameProof, digest};
use super::world_required_capabilities::{
    AuthenticatedSessionCapabilities, SessionCapabilityError,
};
use super::world_spatial::STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY;
use super::{
    AdmissionRetryBudget, ComposedFreshAdmission, SAME_SESSION_GRACE_SECONDS, canonical_uuid,
    log_monster_target_protection_start,
};
use crate::durability::admission_authority_guards::AdmissionGuardStore;
use crate::durability::fresh_admission::{
    FastReconnectAuthorityV1, FastReconnectRefusalV1, FreshAdmissionStore, ReconnectProofDigestV1,
    ReconnectProofOwnerV1,
};
use crate::durability::recovery_evidence_composition::RecoveryEvidenceSubject;
use crate::foundation::FoundationProtocolError as Error;
use crate::foundation::admission_authority_publication::{
    AdmissionAuthorityGuardKeyV1, AdmissionAuthorityGuardStateV1,
};
use crate::foundation::fnd04_verifier::{
    Fnd04EvidenceAuthority, Fnd04EvidenceScope, RecoveryAccountSecurityObservationV2,
    RecoveryCurrentEvidence, RecoveryDurabilityEvidenceSourceV2, RecoverySigningTrustObservationV2,
    VerifiedRecoveryDurabilityFactsV2, fresh_grant_signing_key_id, recovery_source_sealed,
};
use crate::foundation::{
    AuthorityEvidenceFenceV1, CommandId, CompleteFastReconnectBindingV1,
    CompleteFastReconnectDigestsV1, CompleteReconnectAuthorizationV1,
    CompleteReconnectCompletionSourceV1, CompleteReconnectCompletionV1, CompleteReconnectCurrentV1,
    CompleteReconnectDurabilityOperationV1, CompleteReconnectFlowV1, CompleteReconnectOutcomeV1,
    CompleteReconnectProofTransitionV1, CompleteReconnectProofV1, CompleteReconnectRequestKindV1,
    CompleteReconnectSnapshotV1, CompleteReconnectSourceV1, ConnectionGeneration,
    ControlLossEpochRefV1, Fnd02ReconciliationFenceV1, Fnd04EvidenceError, GameSessionState,
    ReconnectAttemptRef, ReconnectCandidateBindingV1, ReconnectCompatibilityEvidenceV1,
    ReconnectDurabilityErrorV1, ReconnectIdentityV1, StateDomainRevisionV1,
};
use oteryn_protocol_oteryn::achievement_notices::STATE_DOMAIN_ACCOUNT_ACHIEVEMENT_NOTICES;
use oteryn_protocol_oteryn::container_tree::STATE_DOMAIN_CONTAINER_VIEWS;
use oteryn_protocol_oteryn::item_view::{
    STATE_DOMAIN_CHARACTER_INVENTORY, STATE_DOMAIN_OPEN_CONTAINER,
};
use oteryn_protocol_oteryn::world_object::STATE_DOMAIN_WORLD_OBJECT_OVERLAY;
use std::collections::HashSet;
use std::sync::{Arc, Mutex};

// Scoped to the polled resume future, so concurrent tests cannot share a barrier.
#[cfg(test)]
#[derive(Default)]
pub(super) struct PrepareTestBarrier {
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
#[cfg(test)]
tokio::task_local! {
    pub(super) static PREPARE_TEST_BARRIER: Arc<PrepareTestBarrier>;
    pub(super) static PRE_RESTORE_TEST_BARRIER: Arc<(tokio::sync::Notify, tokio::sync::Notify)>;
    pub(super) static COMMIT_CAPABILITY_TEST_HOOK: Arc<dyn Fn() -> bool + Send + Sync>;
    pub(super) static LOSS_READ_TEST_BARRIER: Arc<(tokio::sync::Notify, tokio::sync::Notify)>;
}

/// Candidate lifetime: the widest the 5 s evidence freshness allows (FND-04B §18).
const CANDIDATE_LIFETIME_SECONDS: i64 = 5;

/// The owning reconnect source: current facts resolved once by the owner before the decision,
/// with the Recovery V2 observations the credential was just verified against. The durable
/// adapter independently rebinds session, loss, claims, runtime guard and budget and
/// revalidates the credential against the registered floors it locks.
struct ChannelResumeSource {
    current: Mutex<CompleteReconnectCurrentV1>,
    credential: ResumeSourceCredential,
}

enum ResumeSourceCredential {
    Recovery(Box<PlatformRecoverySource>),
    Fast(Box<FastSource>),
}

struct PlatformRecoverySource {
    signing: RecoverySigningTrustObservationV2,
    security: RecoveryAccountSecurityObservationV2,
}

struct FastSource {
    key: Arc<GameReconnectKey>,
    session: ProofSession,
    minimum_generation: u64,
    material: Box<[u8]>,
    binding: CompleteFastReconnectBindingV1,
    account_id: String,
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

/// The durable adapter's report of one PREPARE/COMMIT outcome, handed to the flow once.
struct Completion(Option<CompleteReconnectCompletionV1>);
impl recovery_source_sealed::Sealed for Completion {}
impl CompleteReconnectCompletionSourceV1 for Completion {
    fn take_complete_reconnect_completion(
        &mut self,
        _operation: &CompleteReconnectDurabilityOperationV1,
    ) -> Result<Option<CompleteReconnectCompletionV1>, ReconnectDurabilityErrorV1> {
        Ok(self.0.take())
    }
}

/// Deterministic, non-zero attempt identity of one candidate transport.
fn attempt_ref(attempt: &ResumeAttempt<'_>) -> Option<ReconnectAttemptRef> {
    let bytes = attempt.transport.to_bytes();
    let value = u64::from_be_bytes(bytes[..8].try_into().ok()?);
    ReconnectAttemptRef::new(value.max(1)).ok()
}

/// A resume read that could not decide refuses as `Unavailable`, as it did before NBRESUME:
/// a storage error must not turn a reconnectable session into a permanent rejection. The
/// caller retries it in place within the shared admission budget.
fn resume_read_refusal(_error: crate::durability::DurabilityError) -> AdmissionRefusal {
    AdmissionRefusal::Unavailable
}

async fn wait_for_loss_publication(
    published: impl std::future::Future<Output = ()>,
    deadline: tokio::time::Instant,
) -> bool {
    tokio::time::timeout_at(deadline, published).await.is_ok()
}

impl ComposedFreshAdmission<'_, '_, '_> {
    /// `wrote` is set before the first step that may write (the capability-mismatch release
    /// or PREPARE): until then a refusal wrote nothing and the resume may be repeated. After
    /// PREPARE, each durable read and an unissued PREPARE or COMMIT pass is retried on a busy
    /// holder under `retry` (NODEBOOT-1), so a busy holder no longer closes the resume.
    pub(super) async fn resume_lost<'a>(
        &'a self,
        retry: &AdmissionRetryBudget<'_>,
        attempt: ResumeAttempt<'_>,
        wrote: &mut bool,
        mut input: Option<&mut Option<super::input_gate::InputPermit<'a>>>,
        fast_proof: Option<&VerifiedGameProof>,
    ) -> Result<AdmittedSession, AdmissionRefusal> {
        use AdmissionRefusal::{Rejected, Unavailable};
        if self
            .states
            .player_trades
            .transitioning(attempt.game_session_id)
        {
            self.optional_spell_lane_permit().await.ok_or(Unavailable)?;
        }
        let mut loss_deadline = tokio::time::Instant::now()
            + std::time::Duration::from_secs(
                u64::try_from(SAME_SESSION_GRACE_SECONDS).map_err(|_| Unavailable)?,
            );
        let mut lost = loop {
            // Register before looking: publication between the lookup and the wait must wake us.
            let mut published = std::pin::pin!(self.states.lost_changed.notified());
            published.as_mut().enable();
            let lost = self
                .states
                .lost
                .lock()
                .map_err(|_| Unavailable)?
                .get(&attempt.game_session_id)
                .copied();
            if let Some(lost) = lost {
                break lost;
            }
            {
                // The durable loss commit is visible before the loss task finishes its
                // runtime mark, cleanup and lost-entry publication. This is readiness,
                // not a permanent rejection. Wait for that local publication independently
                // of the busy-holder admission budget: the session remains reconnectable for
                // the full grace window, and the loss task does not use this notification.
                let (session, now) = retry
                    .retry_unavailable(async || {
                        FreshAdmissionStore::from_root(self.root.clone())
                            .current_session_at(attempt.game_session_id)
                            .await
                            .map_err(resume_read_refusal)
                    })
                    .await?;
                if fast_proof.is_some() {
                    check_fast_session(
                        session.session_state(),
                        session.current_original_grace_deadline(),
                        now,
                    )?;
                }
                if session.session_state() != GameSessionState::Reconnectable {
                    return Err(Rejected);
                }
                if let Some(durable_deadline) = session
                    .current_original_grace_deadline()
                    .and_then(|deadline| u64::try_from(deadline.saturating_sub(now).max(0)).ok())
                    .map(|remaining| {
                        tokio::time::Instant::now() + std::time::Duration::from_secs(remaining)
                    })
                {
                    loss_deadline = loss_deadline.min(durable_deadline);
                }
            }
            // The loss publisher must read back the durable receipt before it
            // can publish the runtime mark. Yield our holder turn to that owner.
            if !self
                .root
                .without_holder_reservation(wait_for_loss_publication(
                    published,
                    loss_deadline.min(retry.deadline),
                ))
                .await
            {
                return Err(Unavailable);
            }
        };
        let (Some(actor), Some(controller)) = (lost.runtime_actor, lost.controller) else {
            return Err(Rejected);
        };
        let game_key = fast_proof.map(|proof| Arc::clone(&proof.key));
        if game_key.is_some()
            && (self.world_id != lost.world_id || self.channel_id != lost.channel_id)
        {
            return Err(invalid_game_proof());
        }
        let token = std::str::from_utf8(attempt.recovery_material).map_err(|_| Rejected)?;
        let key_id = if game_key.is_some() {
            None
        } else {
            Some(fresh_grant_signing_key_id(token).ok_or(Rejected)?)
        };
        let account =
            crate::domain::AccountId::from_bytes(controller.account_id).map_err(|_| Rejected)?;
        let store = FreshAdmissionStore::from_root(self.root.clone())
            .with_house_lifecycle_owner(self.holder);
        let session_id = lost.game_session_id;
        let (session, initial_now) = retry
            .retry_unavailable(async || {
                store
                    .current_session_at(session_id)
                    .await
                    .map_err(resume_read_refusal)
            })
            .await?;
        let character_id =
            crate::domain::CharacterId::from_bytes(*session.commit().character_id().as_bytes())
                .map_err(|_| Rejected)?;
        if retry
            .retry_unavailable(async || {
                self.root
                    .staff_admission_banned(self.character, account, character_id)
                    .await
                    .map_err(resume_read_refusal)
            })
            .await?
        {
            return Err(Rejected);
        }
        if fast_proof.is_some() {
            check_fast_session(
                session.session_state(),
                session.current_original_grace_deadline(),
                initial_now,
            )?;
        }
        let epoch = session.current_control_loss_epoch().ok_or(Rejected)?;
        if session.session_state() != GameSessionState::Reconnectable {
            return Err(Rejected);
        }
        let fence = super::item_fence_of(session).ok_or(Rejected)?;
        if fence.connection_generation.get() != lost.continuity.connection_generation
            || retry
                .retry_unavailable(async || {
                    self.root
                        .staff_lost_session_kicked(
                            self.character,
                            self.holder,
                            fence,
                            account,
                            epoch,
                        )
                        .await
                        .map_err(resume_read_refusal)
                })
                .await?
        {
            return Err(Rejected);
        }
        let account_id = canonical_uuid(&controller.account_id);
        let attempt_ref = attempt_ref(&attempt).ok_or(Unavailable)?;
        let prepare_permit = PreparePermit::acquire(&self.states.reconnect_preparing, session_id)
            .ok_or_else(|| {
            fast_or(
                fast_proof.is_some(),
                Error::ReconnectPreparedStale,
                Unavailable,
            )
        })?;
        let budget = retry
            .retry_unavailable(async || recovery_budget_of(&store, session_id, epoch).await)
            .await?;
        if budget
            .check_candidate(attempt_ref, attempt.transport)
            .is_err()
            || budget.entries().iter().any(|entry| {
                entry.disposition
                    == crate::foundation::RetainedRecoveryAttemptDispositionV1::Prepared
            })
        {
            return Err(fast_or(
                fast_proof.is_some(),
                Error::ReconnectPreparedStale,
                Rejected,
            ));
        }
        if let Some(key_id) = &key_id {
            retry
                .retry_unavailable(async || {
                    self.evidence
                        .refresh_recovery(self.root, self.holder, &account_id, key_id)
                        .await
                        .map_err(|_| Unavailable)
                })
                .await?;
        }

        #[cfg(test)]
        if let Ok(barrier) = LOSS_READ_TEST_BARRIER.try_with(Arc::clone) {
            barrier.0.notify_one();
            barrier.1.notified().await;
        }
        // NBRESUME: retain completed reads/evidence when the next holder is busy.
        // Restarting the entire pre-write attempt can repeatedly lose this same
        // read to background work and exhaust the admission budget without progress.
        let (loss, loss_decided_at) = retry
            .retry_unavailable(async || {
                store
                    .owning_loss(session_id, epoch)
                    .await
                    .map_err(resume_read_refusal)
            })
            .await?
            .ok_or(Rejected)?;
        let scope = session.current_runtime_scope();
        let character = session.commit().character_id();
        let keys = [
            AdmissionAuthorityGuardKeyV1::Account {
                account_id: account_id.clone(),
            },
            AdmissionAuthorityGuardKeyV1::Character(character),
        ];
        let rows = retry
            .retry_unavailable(async || {
                AdmissionGuardStore::from_root(self.root.clone())
                    .load(&keys)
                    .await
                    .map_err(resume_read_refusal)
            })
            .await?
            .into_iter()
            .collect::<Option<Vec<_>>>()
            .ok_or(Rejected)?;
        use super::session_ingress::{ItemMutationReceipt, UseReceipt};
        let pending_house_move = matches!(
            scope,
            crate::foundation::RuntimeScopeRefV1::Instance { .. }
        ) && matches!(
            self.states.command_ingress.pending_use_receipt(session_id, Some(fence)).ok_or(Unavailable)?,
            Some((_, _, UseReceipt::ItemMutation(receipt)))
                if matches!(receipt.as_ref(), ItemMutationReceipt::HouseMove(_) | ItemMutationReceipt::Move | ItemMutationReceipt::UnissuedMove)
        );
        let runtime_publication = retry
            .retry_unavailable(async || {
                // Authenticating the replacement needs the origin policy.
                // Applying the House ACL here would hide a committed receipt.
                if pending_house_move {
                    store
                        .recovery_runtime_publication_for_house_move_receipt(session_id)
                        .await
                } else {
                    store.recovery_runtime_publication(session_id).await
                }
                .map_err(resume_read_refusal)
            })
            .await?
            .ok_or(Rejected)?;
        let AdmissionAuthorityGuardKeyV1::Runtime(policy_scope) = &runtime_publication.key else {
            return Err(Unavailable);
        };
        let policy_scope = *policy_scope;
        let AdmissionAuthorityGuardStateV1::Runtime {
            ownership_generation: policy_generation,
            ruleset_revision,
            content_revision,
            map_revision,
            world_policy_revision,
            ..
        } = &runtime_publication.state
        else {
            return Err(Unavailable);
        };
        let recovery = RecoveryCurrentEvidence {
            account_id: account_id.clone(),
            character_id: character,
            world_id: session.commit().world_id(),
            ruleset_revision: ruleset_revision.clone(),
            content_revision: content_revision.clone(),
            map_revision: map_revision.clone(),
            world_policy_revision: world_policy_revision.clone(),
        };
        let subject = key_id
            .map(|key_id| RecoveryEvidenceSubject::new(account_id.clone(), key_id))
            .transpose()
            .map_err(|_| Rejected)?;
        let verify = || async {
            self.root
                .verify_registered_recovery(
                    self.holder,
                    subject.as_ref().ok_or(Rejected)?,
                    token,
                    &recovery,
                )
                .await
                .map_err(resume_read_refusal)?
                .map_err(|_| Rejected)
        };
        let verified: Option<VerifiedRecoveryDurabilityFactsV2> = if subject.is_some() {
            Some(retry.retry_unavailable(async || verify().await).await?)
        } else {
            None
        };
        let proof_session = ProofSession {
            session: session_id,
            character,
            world: self.world_id,
            generation: session.current_connection_generation(),
        };
        let fast_authority = if let Some(verified) = fast_proof {
            if proof_session.generation != verified.session.generation
                || proof_session.character != verified.session.character
            {
                return Err(invalid_game_proof());
            }
            let owner = ReconnectProofOwnerV1 {
                session: session_id,
                account: account_id.clone(),
                character,
                world: self.world_id,
                channel: self.channel_id,
                generation: proof_session.generation,
            };
            let proof = ReconnectProofDigestV1 {
                digest: digest(attempt.recovery_material),
                expires_at: verified.expires_at,
            };
            retry
                .retry_unavailable(async || {
                    self.evidence
                        .refresh_recovery_account(self.root, self.holder, &account_id)
                        .await
                        .map_err(|_| Unavailable)
                })
                .await?;
            let (authority, clock) = retry
                .retry_unavailable(async || {
                    // Start the monotonic window before sampling the database clock, so
                    // holder and network latency can only shorten the peer's wait.
                    let sampled_at = tokio::time::Instant::now();
                    let observed = store
                        .observe_reconnect_proof(self.holder, owner.clone(), proof)
                        .await
                        .map_err(resume_read_refusal)?;
                    Ok(observed.map(|(authority, now_ms)| (authority, (sampled_at, now_ms))))
                })
                .await?
                .map_err(|refusal| {
                    AdmissionRefusal::Classified(match refusal {
                        FastReconnectRefusalV1::ProofExpired => Error::ReconnectProofInvalid,
                        FastReconnectRefusalV1::ProofNoLongerCurrent => {
                            Error::ReconnectPreparedStale
                        }
                        FastReconnectRefusalV1::SecurityDenied => Error::ReconnectNotEligible,
                        FastReconnectRefusalV1::SecurityUnavailable => {
                            Error::ReconnectReconciliationUnavailable
                        }
                    })
                })?;
            Some((authority, proof, clock))
        } else {
            None
        };
        // Resolve issued stash mutations from the original owner before checking
        // whether the replacement can be placed or use the Steward/locker.
        let stash_reconciled = retry
            .retry_durability("resume_stash_receipt", || {
                super::connection::serve::stash_recovery::reconcile(
                    self,
                    lost,
                    &self.states.command_ingress,
                )
            })
            .await
            .map_err(resume_read_refusal)?;
        if !stash_reconciled {
            // An inline miss is not proof of absence. The owner rechecks the ordinal
            // under the original fence and its command locks, then settles it.
            let settled = retry
                .retry_durability("resume_stash_absence", || {
                    super::connection::serve::stash_recovery::settle_absent(self, session_id)
                })
                .await
                .map_err(resume_read_refusal)?;
            if !settled {
                return Err(Unavailable);
            }
        }
        // The Forge receipt belongs to the original fence and needs no live
        // placement, item handles or replacement control.
        Box::pin(super::item_forge::recover_pending(self, &lost))
            .await
            .ok_or(Unavailable)?;
        // Resolve the original purchase under verified replacement authority before
        // consulting placement or live actor state. The receipt read never reissues it.
        if !matches!(
            tokio::time::timeout(
                std::time::Duration::from_secs(10),
                Box::pin(super::npc_trade_command::recover_packed_trade(self, &lost)),
            )
            .await,
            Ok(Some(()))
        ) {
            return Err(Unavailable);
        }
        #[cfg(test)]
        if let Ok(barrier) = PREPARE_TEST_BARRIER.try_with(Arc::clone) {
            if barrier.delay {
                // Model a pre-lock read still owning the root on a slow runner.
                let delayed = Arc::clone(&barrier);
                (match self.root.checkout_semantic_pass().checkout_outcome() {
                    crate::durability::CheckoutOutcome::Acquired(pass) => Ok(pass),
                    crate::durability::CheckoutOutcome::Busy(busy) => {
                        crate::gameplay_transport::flag_busy(busy);
                        Err(Unavailable)
                    }
                    crate::durability::CheckoutOutcome::Failed(error) => {
                        crate::gameplay_transport::report_checkout_failure(&error);
                        Err(Unavailable)
                    }
                })?
                .run(move |_, _| {
                    Box::pin(async move {
                        delayed.entered.notify_one();
                        delayed.release.notified().await;
                        Ok(())
                    })
                })
                .await
                .map_err(|_| Unavailable)?;
            }
            barrier.ready.notify_one();
            if barrier.pause_before_house_placement {
                barrier.release.notified().await;
            }
        }
        let proof_deadline = match (&verified, &fast_authority) {
            (Some(verified), None) => verified.accepted_deadline(),
            (None, Some((fast, _, _))) => fast.accepted_deadline,
            _ => return Err(Rejected),
        };
        // PREPARE is decided at a durable time sampled after verification, as COMMIT does with
        // `final_now`: the verifier stamps `verified_at` from its own later clock sample and
        // revalidation refuses any earlier `now`, so a sample taken before `verify()` loses the
        // resume whenever a second boundary falls between the two.
        let sample_time = || async {
            let (_, now) = retry
                .retry_unavailable(async || {
                    store
                        .current_session_at(session_id)
                        .await
                        .map_err(resume_read_refusal)
                })
                .await?;
            Ok::<_, AdmissionRefusal>(now)
        };
        let check_time = |now| {
            if now < loss_decided_at
                || verified
                    .as_ref()
                    .is_some_and(|verified| now < verified.verified_at())
            {
                return Err(Unavailable);
            }
            if now > loss.observation.original_grace_deadline {
                return Err(fast_or(
                    fast_proof.is_some(),
                    Error::ReconnectGraceExpired,
                    Rejected,
                ));
            }
            if now > proof_deadline {
                return Err(fast_or(
                    fast_proof.is_some(),
                    Error::ReconnectProofInvalid,
                    Rejected,
                ));
            }
            Ok(())
        };
        check_time(sample_time().await?)?;
        // The client can only resume from what the server already sent. Check the
        // claim against the predecessor's sequence before recovery synthesizes an
        // unsent retained result and raises the continuity sequence.
        if attempt.last_applied_server_sequence > lost.continuity.server_sequence {
            return Err(Rejected);
        }
        // Recover under authenticated replacement authority and the original loss epoch.
        let recovered_npc = tokio::time::timeout(std::time::Duration::from_secs(10), async {
            self.recover_pending_soul_war_source_use(actor, lost.game_session_id)
                .await
                && Box::pin(self.prepare_quest_dialogue_resume(lost.game_session_id)).await
                && self.prepare_grizzly_npc_resume(&lost).await
                && retry
                    .retry_unavailable(async || {
                        Box::pin(self.prepare_quest_npc_resume(&lost))
                            .await
                            .then_some(())
                            .ok_or(Unavailable)
                    })
                    .await
                    .is_ok()
                && self
                    .reconcile_quest_callback_receipts(lost.game_session_id)
                    .await
        })
        .await;
        if !matches!(recovered_npc, Ok(true)) {
            return Err(Unavailable);
        }
        if !super::hireling::recover_pending_lamp_ingress(self, &lost).await {
            return Err(Unavailable);
        }
        // Reconcile the exact outstanding command before a resumed stream can open.
        // Bank recovery uses the original ordinal and wire saved by the Bank owner.
        let recover_pending = || async {
            match tokio::time::timeout(
                std::time::Duration::from_secs(10),
                Box::pin(self.recover_pending_use_receipt_at_loss(&lost, Some(epoch))),
            )
            .await
            {
                Ok(Some(())) => Ok(()),
                Ok(None) | Err(_) => Err(Unavailable),
            }
        };
        self.reconcile_bed_use(&lost, retry).await?;
        recover_pending().await?;
        let recovered_command = if let Some(key) = self
            .states
            .command_ingress
            .committed_receipt_for_resume(&lost)
            .ok_or(Rejected)?
        {
            let proof = retry
                .retry_durability("resume_command_receipt", || {
                    store.read_reconnect_command_receipt(self.holder, session, key)
                })
                .await
                .map_err(resume_read_refusal)?
                .ok_or(Rejected)?;
            let (rejected, payload) =
                committed_reply_payload(lost.continuity.selected_capabilities, &proof.reply)
                    .ok_or(Rejected)?;
            let proof = Arc::new(proof);
            self.states
                .command_ingress
                .complete_committed_receipt(&lost, Arc::clone(&proof), rejected, &payload)
                .ok_or(Rejected)?;
            Some(proof)
        } else {
            None
        };
        self.recover_reply_receipt(retry, &lost, attempt.last_applied_server_sequence)
            .await?;
        self.states
            .command_ingress
            .recover_trade_continuity(&mut lost)
            .ok_or(Rejected)?;
        if !self.states.command_ingress.resumable(&lost) {
            return Err(Rejected);
        }
        // Activities also use Instance scopes. Only a native House resident
        // resumes through the named-House custody and ACL owner.
        let house_resume = self
            .runtime
            .lock()
            .await
            .house_actor_state(actor, session_id)
            .is_ok();
        if house_resume
            && !retry
                .retry_durability("resume_house_placement_before_prepare", || {
                    self.read_house_resume(actor, session_id)
                })
                .await
                .map_err(resume_read_refusal)?
        {
            return Err(Rejected);
        }
        let (facts, source_revision) = {
            let runtime = self.runtime.lock().await;
            let facts = if house_resume {
                let house = runtime
                    .house_actor_state(actor, session_id)
                    .map_err(|_| Rejected)?;
                if house.scope != scope
                    || house.generation != session.current_scope_generation()
                    || house.lease != session.current_character_lease()
                {
                    return Err(Rejected);
                }
                runtime.house_player_control_facts(actor, session_id)
            } else {
                runtime.player_control_facts(actor, session_id)
            }
            .map_err(|_| Rejected)?;
            (facts, runtime.binding().source_revision())
        };
        if facts.control_loss.map(|mark| mark.epoch) != Some(epoch.get()) {
            return Err(Rejected);
        }
        let now = sample_time().await?;
        check_time(now)?;
        let store = match recovered_command {
            Some(proof) => store.with_recovered_command(proof),
            None => store,
        };
        let identity = ReconnectIdentityV1::new(
            session_id,
            attempt_ref,
            &account_id,
            character,
            session.commit().world_id(),
            scope,
        )
        .map_err(|_| Rejected)?;
        let predecessor = session.current_connection_generation();
        let successor = predecessor.get().checked_add(1).ok_or(Unavailable)?;
        let candidate = ReconnectCandidateBindingV1::new(
            session_id,
            attempt_ref,
            ConnectionGeneration::new(successor).map_err(|_| Unavailable)?,
            attempt.transport,
            // Never outlive the verified evidence or the original grace: the Foundation
            // refuses a candidate deadline past either, and the evidence was observed
            // before `now` was sampled, so `now + 5` can exceed it by a second boundary.
            now.checked_add(CANDIDATE_LIFETIME_SECONDS)
                .ok_or(Unavailable)?
                .min(proof_deadline)
                .min(loss.observation.original_grace_deadline),
        )
        .map_err(|_| Rejected)?;
        let mut domains = vec![
            StateDomainRevisionV1::new(
                STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY,
                lost.continuity.spatial_revision,
            )
            .map_err(|_| Unavailable)?,
            // Inert for a session with capability 18: it is never sent domain 2, so this is 0.
            StateDomainRevisionV1::new(
                STATE_DOMAIN_WORLD_OBJECT_OVERLAY,
                lost.continuity.overlay_revision,
            )
            .map_err(|_| Unavailable)?,
        ];
        // ITEM-VIEW-1b: with capability 4, the domain 9 and 11 high-water revisions. The
        // handle counter travels in the carried continuity; the resumed snapshot reissues fresh
        // handles above it and every older handle is STALE.
        if lost
            .continuity
            .selected_capabilities
            .domain_selected(STATE_DOMAIN_CHARACTER_INVENTORY)
        {
            let item_view = lost.continuity.item_view;
            for (domain, revision) in [
                (
                    STATE_DOMAIN_CHARACTER_INVENTORY,
                    item_view.inventory_revision,
                ),
                (STATE_DOMAIN_OPEN_CONTAINER, item_view.container_revision),
            ] {
                domains
                    .push(StateDomainRevisionV1::new(domain, revision).map_err(|_| Unavailable)?);
            }
        }
        // ACHIEVEMENT-0 §5: with capability 8, the cumulative notice revision the resumed
        // connection's snapshot carries (domain 13, after domains 1 and 2).
        if let Some(revision) = lost.continuity.achievement_notice_revision.filter(|_| {
            lost.continuity
                .selected_capabilities
                .domain_selected(STATE_DOMAIN_ACCOUNT_ACHIEVEMENT_NOTICES)
        }) {
            domains.push(
                StateDomainRevisionV1::new(STATE_DOMAIN_ACCOUNT_ACHIEVEMENT_NOTICES, revision)
                    .map_err(|_| Unavailable)?,
            );
        }
        // BAGS-WIRE-1: with capability 14, the domain 14 high-water revision. Its views closed
        // with the lost connection; the resumed snapshot is empty above it.
        if lost
            .continuity
            .selected_capabilities
            .domain_selected(STATE_DOMAIN_CONTAINER_VIEWS)
        {
            domains.push(
                StateDomainRevisionV1::new(
                    STATE_DOMAIN_CONTAINER_VIEWS,
                    lost.continuity.item_view.views_revision,
                )
                .map_err(|_| Unavailable)?,
            );
        }
        let fnd02 = Fnd02ReconciliationFenceV1::new(
            CommandId::new(lost.continuity.next_command_id).map_err(|_| Unavailable)?,
            Vec::new(),
            lost.continuity.server_sequence,
            domains,
        )
        .map_err(|_| Unavailable)?;
        let mut successor_proof = None;
        let (credential, proof) = match (verified, game_key, fast_authority) {
            (Some(verified), None, None) => {
                let audit = verified.audit();
                let credential =
                    ResumeSourceCredential::Recovery(Box::new(PlatformRecoverySource {
                        signing: audit.signing.clone(),
                        security: audit.security.clone(),
                    }));
                (credential, CompleteReconnectProofV1::V2(Box::new(verified)))
            }
            (None, Some(key), Some((authority, predecessor_proof, clock))) => {
                let issued = key
                    .issue(
                        ProofSession {
                            generation: candidate.connection_generation(),
                            ..proof_session
                        },
                        now,
                    )
                    .ok_or(Unavailable)?;
                let minimum_generation = authority.minimum_generation;
                let compatibility = fast_compatibility(&recovery, authority, key.key_id())?;
                let binding = CompleteFastReconnectBindingV1 {
                    session: session_id,
                    predecessor,
                    attempt: attempt_ref,
                    transport: attempt.transport,
                    proof_generation: predecessor.get(),
                    replacement_proof_generation: successor,
                    verified_at: now,
                    compatibility,
                    durable_digests: Some(CompleteFastReconnectDigestsV1 {
                        channel: self.channel_id,
                        predecessor_hash: predecessor_proof.digest,
                        predecessor_expires_at: predecessor_proof.expires_at,
                        successor_hash: digest(&issued.bytes),
                        successor_expires_at: issued.expires_at,
                    }),
                };
                successor_proof = Some((issued.bytes, clock));
                let credential = ResumeSourceCredential::Fast(Box::new(FastSource {
                    key,
                    session: proof_session,
                    minimum_generation,
                    material: attempt.recovery_material.into(),
                    binding,
                    account_id: account_id.clone(),
                }));
                (credential, CompleteReconnectProofV1::Fast)
            }
            _ => return Err(Rejected),
        };
        let fast_attempt = successor_proof.is_some();
        let missing_capability = if fast_attempt {
            AdmissionRefusal::Classified(
                crate::foundation::FoundationProtocolError::ReconnectCapabilityRequired,
            )
        } else {
            AdmissionRefusal::RecoveryCapabilityRequired
        };
        let grace_deadline = loss.observation.original_grace_deadline;
        let source = Arc::new(ChannelResumeSource {
            current: Mutex::new(CompleteReconnectCurrentV1 {
                snapshot: CompleteReconnectSnapshotV1 {
                    replacement_anchor: None,
                    predecessor_attempts: Vec::new(),
                    account_presence: loss.observation.account_presence.clone(),
                    protection: loss.observation.protection,
                    loss,
                    loss_decided_at,
                    source_authority: scope,
                    source_revision,
                    accepted_source_revision: source_revision,
                    observed_at: now,
                    session,
                    actor_present: true,
                    runtime_ready: true,
                    placement_identity: facts.placement_identity,
                    placement_revision: facts.placement_revision,
                    budget,
                    candidate,
                    proof_transition: CompleteReconnectProofTransitionV1 {
                        owner: scope,
                        revision: source_revision,
                        accepted_revision: source_revision,
                        observed_at: now,
                        predecessor_session: session_id,
                        predecessor_generation: predecessor.get(),
                        successor_session: session_id,
                        successor_generation: successor,
                        candidate,
                    },
                    fnd02,
                    recovery: recovery.clone(),
                    claims: rows[..2].to_vec(),
                },
                prepared: None,
            }),
            credential,
        });
        let authorization = CompleteReconnectAuthorizationV1::authorize(
            source.as_ref(),
            identity.clone(),
            proof,
            now,
        )
        .map_err(|_| Rejected)?;
        let mut flow = CompleteReconnectFlowV1::begin(authorization, None).map_err(|_| Rejected)?;
        // ADMIT0/D1084: only the authenticated and safely classified owner path may
        // reveal a missing requirement. This precedes both PREPARE and the legacy
        // capability-mismatch release: ADMIT0 refusal preserves all current claims.
        // A retained House selection still uses its genuine origin policy
        // publication. Current House ownership/ACL are proved independently;
        // the origin generation is never installed as House session authority.
        if !self.required_capabilities.matches_current(
            policy_scope,
            *policy_generation,
            &recovery.world_policy_revision,
        ) {
            return Err(Rejected);
        }
        let capabilities = self
            .required_capabilities
            .authenticate_resume_support(
                attempt.supported_capabilities,
                lost.continuity.selected_capabilities,
            )
            .map_err(|error| match error {
                SessionCapabilityError::MissingSupport(_) => missing_capability,
                _ => Unavailable,
            })?;
        capabilities
            .revalidate(
                policy_scope,
                *policy_generation,
                &recovery.world_policy_revision,
            )
            .map_err(|_| Rejected)?;
        if capabilities
            .selected()
            .ids()
            .any(|id| !lost.continuity.selected_capabilities.contains(id))
        {
            // Current mandatory requirements cannot widen a retained negotiation.
            return Err(missing_capability);
        }
        // CAP-NEG-1: the resumed session keeps its original selection and never widens it; a
        // client that no longer supports a selected capability falls back to fresh admission.
        // D449: only a resume that passed every other check (the verified recovery credential,
        // the same account, character and World, the session RECONNECTABLE at this epoch within
        // its original grace, the runtime facts, and the complete authorization of its
        // candidate, attempt budget and current claims) ends the lost session in a terminal
        // release with no successor, so that fresh admission finds the character free. Any
        // other refused resume, an exhausted attempt budget included, releases nothing.
        if !lost
            .continuity
            .selected_capabilities
            .resumable_with(attempt.supported_capabilities)
        {
            if now >= grace_deadline {
                return Err(Rejected);
            }
            if fast_attempt {
                return Err(Rejected);
            }
            *wrote = true;
            if join_recovery::retain_join(
                lost,
                JoinAction::CapabilityMismatch {
                    epoch,
                    activity_store: None,
                },
            ) {
                return Err(Rejected);
            }
            let release = self.release_capability_mismatch(lost, epoch).await;
            return Err(capability_mismatch_refusal(release));
        }
        let prepare = Arc::new(
            flow.take_request(CompleteReconnectRequestKindV1::Prepare)
                .map_err(|_| Rejected)?,
        );
        // The resumed session as the candidate connection would serve it.
        let mut resumed = lost;
        // The authenticated boot profile checks requirements, but does not contain
        // dynamically offered mechanics. Retain the original negotiated set exactly.
        resumed.controller = Some(ControllerBinding {
            transport: attempt.transport,
            account_id: controller.account_id,
        });
        resumed.continuity.connection_generation = successor;
        // C2: the lost connection's item fence names its own generation; it is refreshed below
        // from the committed resume, never carried over.
        resumed.item_fence = None;
        *wrote = true;
        let recovery_retained = join_recovery::retain_join(
            AdmittedSession {
                item_fence: Some(
                    crate::durability::item_transfer::CurrentCharacterItemFence {
                        connection_generation: ConnectionGeneration::new(successor)
                            .map_err(|_| Rejected)?,
                        ..fence
                    },
                ),
                ..resumed
            },
            JoinAction::Resume {
                identity: Box::new(identity.clone()),
                operation: None,
                epoch,
                house: house_resume,
            },
        );
        #[cfg(test)]
        if let Ok(barrier) = PREPARE_TEST_BARRIER.try_with(Arc::clone)
            && barrier.pause_before_prepare
        {
            barrier.preparing.notify_one();
            barrier.release.notified().await;
        }
        let prepared = match self
            .decide(
                retry,
                &store,
                prepare,
                source.clone(),
                flow.operation(),
                &capabilities,
            )
            .await
        {
            Ok(outcome @ CompleteReconnectOutcomeV1::Prepared { .. }) => outcome,
            refused => {
                // A PREPARE that landed but could not be proven must not stay named.
                if !recovery_retained {
                    let _ = store.abort_complete_reconnect(&identity).await;
                }
                return Err(refused.err().unwrap_or(Rejected));
            }
        };
        drop(prepare_permit);
        // From the COMMIT until live memory holds the resumed session, no other result of this
        // player is brought into memory. The place is left when this function returns.
        let _place = match self
            .root
            .player_place(
                controller.account_id,
                *fence.character_id.as_bytes(),
                retry.deadline,
            )
            .await
        {
            Ok(place) => place,
            Err(_) => {
                if !recovery_retained {
                    let _ = store.abort_complete_reconnect(&identity).await;
                }
                return Err(fast_or(
                    fast_attempt,
                    Error::ReconnectReconciliationUnavailable,
                    Unavailable,
                ));
            }
        };
        let committed = async {
            if let Some((proof, (sampled_at, now_ms))) = successor_proof {
                let deadline = fast_reconnect_exchange::peer_deadline(
                    sampled_at,
                    now_ms,
                    candidate.prepared_deadline(),
                    retry.deadline,
                )
                .ok_or_else(fast_reconnect_exchange::prepared_expired)?;
                let input = input.as_deref_mut().ok_or(Rejected)?;
                drop(input.take());
                tokio::select! {
                    biased;
                    () = self.states.input_gate.closed() => {
                        let _ = store.abort_complete_reconnect(&identity).await;
                        return Err(Unavailable);
                    }
                    result = fast_reconnect_exchange::prepare(
                        u64::from_be_bytes(attempt_ref.to_be_bytes()), successor, proof, deadline,
                    ) => result?,
                }
                *input = Some(self.states.input_gate.enter().await.ok_or(Unavailable)?);
            }
            let budget = retry
                .retry_unavailable(async || recovery_budget_of(&store, session_id, epoch).await)
                .await?;
            {
                let mut current = source.current.lock().map_err(|_| Unavailable)?;
                current.snapshot.budget = budget;
                current.prepared = Some(Box::new(flow.operation().clone()));
            }
            flow.accept_completion(&mut Completion(Some(CompleteReconnectCompletionV1 {
                operation: flow.operation().clone(),
                outcome: prepared,
            })))
            .map_err(|_| Unavailable)?;
            // COMMIT is reauthorized from a fresh verification at a fresh durable time,
            // never from PREPARE's capability.
            let fresh = if fast_attempt {
                CompleteReconnectProofV1::Fast
            } else {
                CompleteReconnectProofV1::V2(Box::new(
                    retry.retry_unavailable(async || verify().await).await?,
                ))
            };
            let (_, final_now) = retry
                .retry_unavailable(async || {
                    store
                        .current_session_at(session_id)
                        .await
                        .map_err(resume_read_refusal)
                })
                .await?;
            if fast_attempt {
                check_fast_deadlines(final_now, grace_deadline, candidate.prepared_deadline())?;
            }
            if let ResumeSourceCredential::Fast(proof) = &source.credential
                && !proof.key.is_current()
            {
                return Err(invalid_game_proof());
            }
            let authorization = CompleteReconnectAuthorizationV1::reauthorize_history(
                flow.operation().recovery.clone(),
                fresh,
                source.as_ref(),
                final_now,
            )
            .map_err(|_| fast_or(fast_attempt, Error::ReconnectPreparedStale, Rejected))?;
            // The deciding store will independently resolve and check the locked
            // current runtime again; this immutable support never supplies authority.
            flow.resume_prepared(authorization, source.as_ref(), final_now)
                .map_err(|_| fast_or(fast_attempt, Error::ReconnectPreparedStale, Rejected))?;
            let commit = Arc::new(
                flow.take_request(CompleteReconnectRequestKindV1::Commit)
                    .map_err(|_| fast_or(fast_attempt, Error::ReconnectPreparedStale, Rejected))?,
            );
            join_recovery::retain_resume_operation(flow.operation());
            let outcome = self
                .decide(
                    retry,
                    &store,
                    commit,
                    source.clone(),
                    flow.operation(),
                    &capabilities,
                )
                .await?;
            if outcome == CompleteReconnectOutcomeV1::SigningKeyInactive {
                return Err(invalid_game_proof());
            }
            if fast_attempt && outcome == CompleteReconnectOutcomeV1::Rejected {
                if let ResumeSourceCredential::Fast(proof) = &source.credential
                    && !proof.key.is_current()
                {
                    return Err(invalid_game_proof());
                }
                let (_, now) = retry
                    .retry_unavailable(async || {
                        store
                            .current_session_at(session_id)
                            .await
                            .map_err(resume_read_refusal)
                    })
                    .await?;
                check_fast_deadlines(now, grace_deadline, candidate.prepared_deadline())?;
                return Err(AdmissionRefusal::Classified(Error::ReconnectPreparedStale));
            }
            Ok(outcome)
        }
        .await;
        match committed {
            Ok(CompleteReconnectOutcomeV1::Committed { .. }) => {
                join_recovery::retain_committed_session(AdmittedSession {
                    item_fence: Some(
                        crate::durability::item_transfer::CurrentCharacterItemFence {
                            connection_generation: ConnectionGeneration::new(successor)
                                .map_err(|_| Rejected)?,
                            ..fence
                        },
                    ),
                    ..resumed
                });
            }
            Err(
                AdmissionRefusal::Unavailable
                | AdmissionRefusal::Classified(Error::ReconnectReconciliationUnavailable),
            ) => {
                // The COMMIT may have landed without proof. If it did, the session is ACTIVE on
                // a candidate that will never serve: release it (only that exact transport),
                // never strand it. If it did not, withdraw the prepared attempt.
                if !recovery_retained {
                    let _ = self.release_abandoned(resumed).await;
                    let _ = store.abort_complete_reconnect(&identity).await;
                }
                return Err(fast_or(
                    fast_attempt,
                    Error::ReconnectReconciliationUnavailable,
                    Unavailable,
                ));
            }
            refused => {
                if !recovery_retained {
                    let _ = store.abort_complete_reconnect(&identity).await;
                }
                return Err(refused.err().unwrap_or(Rejected));
            }
        }
        // The durable session is ACTIVE on the candidate connection: the still-present actor
        // is controlled again, from the lost connection's FND-02 continuity. The durable
        // switch stands even if the runtime mark could not be cleared.
        if house_resume {
            #[cfg(test)]
            if let Ok(barrier) = PREPARE_TEST_BARRIER.try_with(Arc::clone)
                && barrier.pause_after_house_commit
            {
                barrier.committed.notify_one();
                barrier.readback_release.notified().await;
            }
            let valid = retry
                .retry_durability("resume_house_placement", || {
                    self.read_house_resume(actor, session_id)
                })
                .await;
            match valid {
                Ok(true) => {}
                Ok(false) => {
                    if recovery_retained {
                        return Err(Rejected);
                    }
                    let released = self.release_abandoned_session(resumed).await;
                    return Err(capability_mismatch_refusal(released));
                }
                Err(_) => return Err(Unavailable),
            }
        }
        #[cfg(test)]
        if let Ok(barrier) = PRE_RESTORE_TEST_BARRIER.try_with(Arc::clone) {
            barrier.0.notify_one();
            barrier.1.notified().await;
        }
        self.restore_committed_resume(
            resumed,
            epoch,
            house_resume,
            lost.continuity.connection_generation,
        )
        .await?;
        // C2: the resumed session's item fence, from a current durable read of the session the
        // COMMIT made ACTIVE on this candidate connection. An unreadable or already moved
        // session leaves it `None`: the resume stands, and a chest `USE` is refused.
        #[cfg(test)]
        if let Ok(barrier) = PREPARE_TEST_BARRIER.try_with(Arc::clone)
            && barrier.readback
        {
            barrier.committed.notify_one();
            barrier.readback_release.notified().await;
        }
        // MAINRED14: a busy holder is not missing authority. Without this fence the first
        // resumed command cannot reconcile retained NPC work and disconnects after its
        // snapshot. Retry only the read, never the already committed reconnect.
        let current = AdmissionRetryBudget::for_command(self.root)
            .retry_durability("resume_item_fence", async || {
                store.current_session_at(session_id).await
            })
            .await;
        self.states.npc_conversations.acknowledge_replies(
            resumed.game_session_id,
            attempt.last_applied_server_sequence,
            true,
        );
        if let Ok((current, _)) = current
            && current.session_state() == GameSessionState::Active
            && current.current_connection_generation().get() == successor
            && current.current_transport() == Some(attempt.transport)
        {
            resumed.item_fence = super::item_fence_of(current);
            join_recovery::retain_committed_session(resumed);
            return Ok(resumed);
        }
        if recovery_retained {
            return Err(Unavailable);
        }
        Ok(resumed)
    }

    pub(super) async fn restore_committed_resume(
        &self,
        resumed: AdmittedSession,
        epoch: ControlLossEpochRefV1,
        house_resume: bool,
        predecessor: u64,
    ) -> Result<(), AdmissionRefusal> {
        use AdmissionRefusal::Unavailable;
        let actor = resumed.runtime_actor.ok_or(Unavailable)?;
        let session_id = resumed.game_session_id;
        let successor = resumed.continuity.connection_generation;
        let reset_cooldowns = {
            // A PvP hit or spell batch that still holds the actor would refuse the restore and
            // leave it without control. Its owner keeps the lane until the batch is resolved.
            // Without such a batch the lane belongs to unrelated work: wait one command window.
            let mut lane =
                super::with_fresh_command_window(self.optional_spell_lane_permit()).await;
            let mut runtime = self.runtime.lock().await;
            if lane.is_none() && runtime.spell_batch_pending(actor) {
                drop(runtime);
                lane = self.optional_spell_lane_permit().await;
                runtime = self.runtime.lock().await;
                if lane.is_none() && runtime.spell_batch_pending(actor) {
                    return Err(Unavailable);
                }
            }
            let previous = if house_resume {
                runtime.house_player_control_facts(actor, session_id)
            } else {
                runtime.player_control_facts(actor, session_id)
            };
            // A replay of an already restored epoch returns success without starting a window.
            let starts_protection = previous.is_ok_and(|facts| {
                facts
                    .control_loss
                    .is_some_and(|loss| loss.epoch == epoch.get())
            });
            let now = self.owner_now().get();
            let restored = if house_resume {
                runtime
                    .restore_house_control_after_committed_reentry(
                        actor,
                        session_id,
                        epoch.get(),
                        now,
                    )
                    .map_err(|_| Unavailable)?;
                true
            } else {
                runtime
                    .restore_control_after_committed_reentry(actor, session_id, epoch.get(), now)
                    .is_ok()
            };
            if starts_protection && restored {
                log_monster_target_protection_start("reentry", now);
            }
            // A resumed connection starts with an empty tutorial notice snapshot.
            self.states.tutorial_sessions.discard_notices(session_id);
            // SPELL-D8 §8.2: the Serene initialization evaluation runs in this owner step,
            // before the resumed actor's first command. An actor without spell state has none.
            let mut states = self.states.spell_states.lock().await;
            states.replace_cooldown_transport(actor, session_id, successor);
            // M06-CLOSE: the resumed transport takes over the session's pending door closes.
            let stranded = self.states.step_publications.resume(
                actor,
                session_id,
                states.cooldown_transport_generation(actor, session_id),
            );
            // A blocked-source portal STEP whose callback a busy holder deferred would leave
            // the actor on the blocked tile: return it to its origin before control resumes.
            if let Some(map) = self.bundle_map() {
                for (index, origin, entered) in stranded {
                    if let Some(callback) = self.callback_content().get(index)
                        && runtime.read_actor_position(actor) == Ok(entered)
                    {
                        self.refuse_quest_step(
                            None,
                            &mut runtime,
                            &mut states,
                            actor,
                            session_id,
                            map,
                            callback,
                            entered,
                            origin,
                            true,
                            None,
                        );
                    }
                }
            }
            self.finish_resumed_drink(&runtime, &mut states, actor, session_id);
            if house_resume {
                let _ = states.resume_house(&runtime, actor, session_id, self.owner_now());
                false
            } else {
                let _ = states.resume(&runtime, actor, session_id, self.owner_now());
                self.finish_resumed_kooldown_aid(&runtime, &mut states, actor, session_id)
            }
        };
        if reset_cooldowns {
            self.kooldown_aid_notice(session_id);
        }
        if let Ok(generation) = ConnectionGeneration::new(successor) {
            self.states
                .command_ingress
                .rebind_retained_reply_after_resume(session_id, predecessor, generation);
        }
        Box::pin(self.refresh_recovered_appearance(resumed, actor)).await;
        self.forget_lost(session_id, predecessor);
        Ok(())
    }

    /// One PREPARE or COMMIT through the durable adapter; an unproven outcome is reconciled
    /// from the immutable receipts, never decided twice. The reconciliation read is retried
    /// on a busy holder under `retry`. A pass that found the holder busy was never issued: once
    /// the receipts prove it absent, it is applied again under `retry` (NODEBOOT-1). An issued
    /// pass that left no receipt is final, as before.
    async fn decide(
        &self,
        retry: &AdmissionRetryBudget<'_>,
        store: &FreshAdmissionStore,
        request: Arc<crate::foundation::CompleteReconnectRequestV1>,
        source: Arc<ChannelResumeSource>,
        operation: &CompleteReconnectDurabilityOperationV1,
        capabilities: &AuthenticatedSessionCapabilities,
    ) -> Result<CompleteReconnectOutcomeV1, AdmissionRefusal> {
        let check = capabilities.current_check();
        #[cfg(test)]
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

/// Serialize evidence refresh and PREPARE on the owning node. After PREPARE
/// the durable budget excludes other contenders, including while awaiting the echo.
struct PreparePermit<'a> {
    preparing: &'a Mutex<HashSet<crate::foundation::GameSessionId>>,
    session: crate::foundation::GameSessionId,
}

impl<'a> PreparePermit<'a> {
    fn acquire(
        preparing: &'a Mutex<HashSet<crate::foundation::GameSessionId>>,
        session: crate::foundation::GameSessionId,
    ) -> Option<Self> {
        if !preparing.lock().ok()?.insert(session) {
            return None;
        }
        Some(Self { preparing, session })
    }
}

impl Drop for PreparePermit<'_> {
    fn drop(&mut self) {
        if let Ok(mut preparing) = self.preparing.lock() {
            preparing.remove(&self.session);
        }
    }
}

pub(super) fn check_fast_session(
    state: GameSessionState,
    grace: Option<i64>,
    now: i64,
) -> Result<(), AdmissionRefusal> {
    let refusal = match state {
        GameSessionState::Active => Error::ReconnectHealthyBindingPresent,
        GameSessionState::Terminal => Error::ReconnectNotEligible,
        GameSessionState::Reconnectable if grace.is_some_and(|deadline| now > deadline) => {
            Error::ReconnectGraceExpired
        }
        GameSessionState::Reconnectable => return Ok(()),
    };
    Err(AdmissionRefusal::Classified(refusal))
}

fn check_fast_deadlines(now: i64, grace: i64, candidate: i64) -> Result<(), AdmissionRefusal> {
    if now > grace {
        return Err(AdmissionRefusal::Classified(Error::ReconnectGraceExpired));
    }
    if now > candidate {
        return Err(fast_reconnect_exchange::prepared_expired());
    }
    Ok(())
}

fn fast_or(fast: bool, code: Error, fallback: AdmissionRefusal) -> AdmissionRefusal {
    if fast {
        AdmissionRefusal::Classified(code)
    } else {
        fallback
    }
}

pub(super) fn invalid_game_proof() -> AdmissionRefusal {
    AdmissionRefusal::Classified(crate::foundation::FoundationProtocolError::ReconnectProofInvalid)
}

fn fast_compatibility(
    recovery: &RecoveryCurrentEvidence,
    authority: FastReconnectAuthorityV1,
    key_id: &str,
) -> Result<ReconnectCompatibilityEvidenceV1, AdmissionRefusal> {
    let trust = AuthorityEvidenceFenceV1::new(
        "game",
        "game_reconnect_proof",
        "same_session",
        key_id,
        key_id,
        authority.decided_at,
    )
    .map_err(|_| AdmissionRefusal::Rejected)?;
    ReconnectCompatibilityEvidenceV1::new(
        1,
        1,
        &recovery.ruleset_revision,
        &recovery.content_revision,
        &recovery.map_revision,
        &recovery.world_policy_revision,
        authority.security_generation,
        authority.account_security,
        trust,
        None,
    )
    .map_err(|_| AdmissionRefusal::Rejected)
}

/// D449: the refusal of a resume refused for the capability mismatch alone. Only a release that
/// ended the session (or found it no longer reconnectable) is final. An unproven release is
/// `Unavailable`: the lost entry stays, and a durable row still holding the lease lifts the
/// release's fence, so a retry repeats the release; grace expiry stays the backstop.
fn capability_mismatch_refusal(release: GraceExpiryResult) -> AdmissionRefusal {
    match release {
        GraceExpiryResult::Released | GraceExpiryResult::NotApplicable => {
            AdmissionRefusal::Rejected
        }
        GraceExpiryResult::Unknown => AdmissionRefusal::Unavailable,
    }
}

async fn recovery_budget_of(
    store: &FreshAdmissionStore,
    session: crate::foundation::GameSessionId,
    epoch: crate::foundation::ControlLossEpochRefV1,
) -> Result<crate::foundation::RetainedRecoveryBudgetV1, AdmissionRefusal> {
    store
        .recovery_budget(session, epoch)
        .await
        .map_err(resume_read_refusal)
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn reconnectable_resume_waits_for_loss_publication() {
        let changed = tokio::sync::Notify::new();
        // Construct the waiter before publication, as `resume_lost` does before reading
        // the local map, so a publication in the lookup-to-await gap cannot be missed.
        let mut published = std::pin::pin!(changed.notified());
        published.as_mut().enable();
        changed.notify_waiters();
        assert!(
            wait_for_loss_publication(
                published,
                tokio::time::Instant::now() + std::time::Duration::from_millis(50)
            )
            .await
        );
    }

    #[tokio::test(start_paused = true)]
    async fn unrelated_loss_publications_do_not_extend_deadline() {
        let changed = Arc::new(tokio::sync::Notify::new());
        let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(60);
        let waiter = tokio::spawn({
            let changed = Arc::clone(&changed);
            async move {
                loop {
                    let mut published = std::pin::pin!(changed.notified());
                    published.as_mut().enable();
                    if !wait_for_loss_publication(published, deadline).await {
                        return tokio::time::Instant::now();
                    }
                }
            }
        });
        for _ in 0..6 {
            tokio::time::advance(std::time::Duration::from_secs(10)).await;
            changed.notify_waiters();
            tokio::task::yield_now().await;
        }
        assert_eq!(waiter.await.expect("waiter"), deadline);
    }

    /// #162 5870253781 (r4122215795, reconnect fence P1): `resume_lost`'s FND-02
    /// reconciliation fence must carry both domain 1 (`WORLD_SPATIAL_VISIBILITY`) and domain 2
    /// (`WORLD_OBJECT_OVERLAY`) revisions after a resume, in ascending domain-id order —
    /// `Fnd02ReconciliationFenceV1::new` itself requires strictly ascending order and refuses
    /// otherwise. This exercises the exact two-entry construction `resume_lost` builds, with the
    /// same domain constants and field types it reads from `lost.continuity`.
    #[test]
    fn reconciliation_fence_carries_both_spatial_and_overlay_domains() {
        let fence = Fnd02ReconciliationFenceV1::new(
            CommandId::new(7).expect("command id"),
            Vec::new(),
            9,
            vec![
                StateDomainRevisionV1::new(STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY, 3)
                    .expect("spatial domain revision"),
                StateDomainRevisionV1::new(STATE_DOMAIN_WORLD_OBJECT_OVERLAY, 2)
                    .expect("overlay domain revision"),
            ],
        )
        .expect("reconciliation fence");
        let domains = fence.domain_revisions();
        assert_eq!(domains.len(), 2);
        assert_eq!(
            domains[0].domain_id(),
            STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY
        );
        assert_eq!(domains[0].revision(), 3);
        assert_eq!(domains[1].domain_id(), STATE_DOMAIN_WORLD_OBJECT_OVERLAY);
        assert_eq!(domains[1].revision(), 2);
    }

    /// The reverse (descending domain-id) order the fence would carry if the overlay entry were
    /// ever placed before the spatial one is refused, proving the ordering in `resume_lost`
    /// matters and is exercised, not incidental.
    #[test]
    fn reconciliation_fence_refuses_descending_domain_order() {
        assert!(
            Fnd02ReconciliationFenceV1::new(
                CommandId::new(1).expect("command id"),
                Vec::new(),
                1,
                vec![
                    StateDomainRevisionV1::new(STATE_DOMAIN_WORLD_OBJECT_OVERLAY, 1)
                        .expect("overlay domain revision"),
                    StateDomainRevisionV1::new(STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY, 1)
                        .expect("spatial domain revision"),
                ],
            )
            .is_err()
        );
    }

    /// ITEM-VIEW-1b: with capabilities 4 and 8 the fence carries domains 1, 2, 9, 11 and 13, in
    /// the ascending order `resume_lost` pushes them.
    #[test]
    fn reconciliation_fence_carries_the_item_view_high_water_revisions_in_order() {
        let fence = Fnd02ReconciliationFenceV1::new(
            CommandId::new(7).expect("command id"),
            Vec::new(),
            9,
            [
                (STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY, 3),
                (STATE_DOMAIN_WORLD_OBJECT_OVERLAY, 2),
                (STATE_DOMAIN_CHARACTER_INVENTORY, 5),
                (STATE_DOMAIN_OPEN_CONTAINER, 4),
                (STATE_DOMAIN_ACCOUNT_ACHIEVEMENT_NOTICES, 1),
            ]
            .into_iter()
            .map(|(domain, revision)| {
                StateDomainRevisionV1::new(domain, revision).expect("domain revision")
            })
            .collect(),
        )
        .expect("reconciliation fence");
        let domains: Vec<_> = fence
            .domain_revisions()
            .iter()
            .map(|domain| (domain.domain_id(), domain.revision()))
            .collect();
        assert_eq!(domains, [(1, 3), (2, 2), (9, 5), (11, 4), (13, 1)]);
    }

    /// D449 (#1708 Codex P2): only a proven release ends the refused resume; an unproven one
    /// stays retryable (`Unavailable`), never a final `Rejected`.
    #[test]
    fn capability_mismatch_refusal_is_final_only_for_a_proven_release() {
        assert_eq!(
            capability_mismatch_refusal(GraceExpiryResult::Released),
            AdmissionRefusal::Rejected
        );
        assert_eq!(
            capability_mismatch_refusal(GraceExpiryResult::NotApplicable),
            AdmissionRefusal::Rejected
        );
        assert_eq!(
            capability_mismatch_refusal(GraceExpiryResult::Unknown),
            AdmissionRefusal::Unavailable
        );
    }
}
