//! On-demand S2 evidence for one fresh admission attempt (OPS-NODE-BOOT-01 D4).
//!
//! The accepted source age is at most five seconds at the authorization
//! boundary, so each attempt fetches the account-security and signing-trust
//! observations it needs and hands them to S2 custody before composition.
//! An acceptance is idempotent by its revision, so nothing is checkpointed
//! before it: after an unknown commit the demand is simply made again.
//! Nothing here interprets the facts: S2 retains them and the composition and
//! commit decide.

use crate::admission_evidence::{
    Facts, Failure, Request, Response, decode_response, encode_request,
};
use crate::durability::DurabilityError;
use crate::durability::DurabilityRoot;
use crate::durability::character_authority::ReconciledCharacterAuthority;
use crate::durability::fresh_admission_composition::{
    FreshAdmissionSubject, ObservedFreshAdmission,
};
use crate::durability::native_admission_source::{
    NativeSourceOperation, NativeSourceSubject, SourceObservation,
};
use crate::durability::runtime_scope_assignment::NodeIncarnationProof;
use crate::native_admission_source::descriptor::{Operation, ProducerDescriptor};
use crate::native_admission_source::{QueuePermit, SourceError, TransientCapacity, http1_mtls};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use std::collections::HashMap;
use std::fmt;
use std::sync::{Arc, PoisonError};
use std::time::Duration;
use tokio::sync::{Mutex, OwnedMutexGuard};

mod shared_trust;

const FRESH_ISSUER: &str = "urn:oteryn:platform:game-admission";
const FRESH_PROFILE: &str = "oteryn-pre-admission-v1";
const FRESH_KEY_PURPOSE: &str = "fresh_admission";
const ACCOUNT_PURPOSE: &str = "platform_security";
const ACCOUNT_SCOPE: &str = "fresh_admission";
const RECOVERY_ISSUER: &str = "urn:oteryn:platform:game-recovery";
const RECOVERY_PROFILE: &str = "oteryn-reauth-recovery-v1";
const RECOVERY_PURPOSE: &str = "existing_actor_recovery";

/// NSRC-QUEUE-WAIT bound for the lane of one account.
const PUBLICATION_QUEUE_WAIT: Duration = Duration::from_millis(1_000);

/// The earliest and the latest retry of an acceptance that found the holder busy.
const ACCEPT_RETRY_FLOOR: Duration = Duration::from_millis(50);
const ACCEPT_RETRY_CEILING: Duration = Duration::from_millis(250);

/// Why a refresh did not complete; never a statement about the account.
///
/// Every field is a fixed token naming the step that failed and its cause, so
/// it can be logged as is: no identifier, credential or response byte.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EvidenceUnavailable {
    step: &'static str,
    cause: &'static str,
    holder_unavailable: bool,
}

impl EvidenceUnavailable {
    const fn new(step: &'static str, cause: &'static str) -> Self {
        Self {
            step,
            cause,
            holder_unavailable: false,
        }
    }

    fn durability(step: &'static str, error: &DurabilityError) -> Self {
        Self {
            holder_unavailable: error.is_holder_unavailable(),
            ..Self::new(step, durability_cause(error))
        }
    }

    /// Whether the refresh failed because the durability holder was busy (or not yet ready),
    /// which fails a pass before any SQL runs, so the whole refresh may be run again.
    #[must_use]
    pub fn holder_busy(&self) -> bool {
        self.holder_unavailable
    }

    /// A temporary failure while reading the upstream source, before S2 accepts
    /// any observation from this attempt.
    #[must_use]
    pub fn source_retryable(&self) -> bool {
        matches!(
            (self.step, self.cause),
            ("exchange", "unavailable" | "io_timeout") | ("response", "unavailable")
        )
    }
}

impl From<SourceError> for EvidenceUnavailable {
    fn from(error: SourceError) -> Self {
        Self::new("exchange", source_cause(&error))
    }
}

impl fmt::Display for EvidenceUnavailable {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "step={} cause={}", self.step, self.cause)
    }
}

/// A fixed log token for a durability failure.
const fn durability_cause(error: &DurabilityError) -> &'static str {
    match error {
        DurabilityError::AdmissionGameSessionLedgerExhausted => "ledger_exhausted",
        DurabilityError::SessionUseAuthorization(_) => "session_use_authorization",
        DurabilityError::Unavailable => "unavailable",
        DurabilityError::Database(_) => "database",
        DurabilityError::Migration(_) => "migration",
        DurabilityError::SchemaIncompatible(_) => "schema_incompatible",
        DurabilityError::InvalidConfiguration => "invalid_configuration",
        DurabilityError::RootNotReady => "root_unavailable",
        DurabilityError::HolderBusy(_) => "holder_busy",
        DurabilityError::RootPassDeadlineExceeded => "pass_deadline",
        DurabilityError::CommitRejected => "commit_rejected",
        DurabilityError::CommitTransactionTimeout => "commit_transaction_timeout",
        DurabilityError::CommitOutcomeUnknown => "commit_unknown",
        DurabilityError::RootTaskFailed => "root_task_failed",
        DurabilityError::InvalidStoredState => "invalid_stored_state",
    }
}

/// A fixed log token for a failed source exchange.
fn source_cause(error: &SourceError) -> &'static str {
    match error {
        SourceError::InvalidDescriptor => "invalid_descriptor",
        SourceError::CapacityExceeded => "capacity_exceeded",
        SourceError::InvalidInput => "invalid_input",
        SourceError::Unauthorized => "unauthorized",
        SourceError::Unavailable => "unavailable",
        SourceError::TimedOut => "timeout",
        SourceError::ServiceUnavailable => "service_unavailable",
        SourceError::OversizedOk => "oversized_ok",
        SourceError::Io(error) if error.kind() == std::io::ErrorKind::TimedOut => "io_timeout",
        SourceError::Io(_) => "io",
        SourceError::Tls(_) => "tls",
    }
}

/// A fixed log token for a decoded response that carries no observation.
const fn response_cause(response: &Response) -> &'static str {
    match response {
        Response::Observed(_) => "observed",
        Response::Failure(Failure::NotFound) => "not_found",
        Response::Failure(Failure::Unavailable) => "unavailable",
        Response::Failure(Failure::Unauthorized) => "unauthorized",
        Response::Failure(Failure::Unsupported) => "unsupported",
    }
}

/// The Platform admission-evidence route and its registered transient capacity.
pub struct FreshEvidenceSource {
    descriptor: ProducerDescriptor,
    capacity: TransientCapacity,
    accounts: AccountLanes,
    /// The fresh signing trust all logins of this node share.
    trust: shared_trust::SharedTrust,
}

/// One demand of an account at a time, from its exchange to its acceptance, so an older
/// observation never arrives after a newer one. Other accounts do not wait.
#[derive(Default)]
struct AccountLanes(std::sync::Mutex<HashMap<String, Arc<Mutex<()>>>>);

impl AccountLanes {
    async fn enter(&self, account_id: &str) -> Result<OwnedMutexGuard<()>, EvidenceUnavailable> {
        let lane = {
            let mut lanes = self.0.lock().unwrap_or_else(PoisonError::into_inner);
            // Only the lanes somebody holds or waits for are kept.
            lanes.retain(|_, lane| Arc::strong_count(lane) > 1);
            Arc::clone(lanes.entry(account_id.to_owned()).or_default())
        };
        enter_lane(lane).await
    }
}

/// NSRC-QUEUE-WAIT: the lane of an account is entered within
/// `PUBLICATION_QUEUE_WAIT`, inside a join or not; a join deadline never extends it.
async fn enter_lane(lane: Arc<Mutex<()>>) -> Result<OwnedMutexGuard<()>, EvidenceUnavailable> {
    tokio::time::timeout(PUBLICATION_QUEUE_WAIT, lane.lock_owned())
        .await
        .map_err(|_| EvidenceUnavailable::new("lane", "queue_wait"))
}

impl FreshEvidenceSource {
    #[must_use]
    pub fn new(descriptor: ProducerDescriptor) -> Self {
        Self {
            descriptor,
            capacity: TransientCapacity::admission(),
            accounts: AccountLanes::default(),
            trust: shared_trust::SharedTrust::default(),
        }
    }

    /// Fetches the current account security of `account_id` into S2 custody.
    pub async fn refresh_account(
        &self,
        root: &DurabilityRoot,
        custody: &NodeIncarnationProof,
        account_id: &str,
    ) -> Result<(), EvidenceUnavailable> {
        let _lane = self.accounts.enter(account_id).await?;
        self.fetch_and_accept(
            root,
            custody,
            &account_request(account_id),
            Operation::ReadAccountSecurityV1,
        )
        .await
        .map(|_| ())
    }

    /// [`Self::refresh_account`], but a busy holder makes only the acceptance wait, until
    /// `until`, and keeps the answer Platform gave. Running the whole refresh again would ask
    /// Platform once more for every busy pass and use up its request limit for this node.
    pub async fn refresh_account_until(
        &self,
        root: &DurabilityRoot,
        custody: &NodeIncarnationProof,
        account_id: &str,
        until: tokio::time::Instant,
    ) -> Result<(), EvidenceUnavailable> {
        let _lane = self.accounts.enter(account_id).await?;
        let (observation, _) = self
            .observe(
                &account_request(account_id),
                Operation::ReadAccountSecurityV1,
            )
            .await?;
        loop {
            let accepted = root
                .accept_native_source_observation(custody, observation.clone())
                .await
                .map_err(|error| EvidenceUnavailable::durability("accept", &error));
            let now = tokio::time::Instant::now();
            match accepted {
                Err(error)
                    if error.holder_busy()
                        && now < until
                        && !crate::durability::holder_wait_forbidden() =>
                {
                    root.wait_holder_retry(
                        (now + ACCEPT_RETRY_FLOOR).min(until),
                        (now + ACCEPT_RETRY_CEILING).min(until),
                    )
                    .await;
                }
                accepted => return accepted,
            }
        }
    }

    /// The public key of `key_id`, while the shared trust answer about it is young. It reads
    /// nothing, so a login can check its grant before the first read.
    #[must_use]
    pub fn young_trust_key(&self, key_id: &str) -> Option<[u8; 32]> {
        self.trust.young_key(key_id)
    }

    /// Fetches the account security. The fresh signing trust of `key_id` is the same for every
    /// login, so logins share one read of it (see [`shared_trust`]).
    pub async fn refresh_fresh_admission(
        &self,
        root: &DurabilityRoot,
        custody: &NodeIncarnationProof,
        account_id: &str,
        key_id: &str,
    ) -> Result<(), EvidenceUnavailable> {
        self.refresh_account(root, custody, account_id).await?;
        self.share_trust(root, custody, key_id).await
    }

    /// The evidence and the composition of one login. The account observation belongs to this
    /// login alone, so it is accepted, published and composed in one pass; the shared trust was
    /// accepted before that in a pass of its own.
    pub async fn compose_fresh_admission(
        &self,
        root: &DurabilityRoot,
        character: &ReconciledCharacterAuthority<'_, '_>,
        holder: &NodeIncarnationProof,
        subject: &FreshAdmissionSubject,
    ) -> Result<ObservedFreshAdmission, EvidenceUnavailable> {
        let _lane = self.accounts.enter(&subject.account_id).await?;
        let request = account_request(&subject.account_id);
        // Not `try_join`: other logins wait for the trust read this one may have started.
        let (observation, trust) = tokio::join!(
            self.observe(&request, Operation::ReadAccountSecurityV1),
            self.share_trust(root, holder, &subject.signing_key_id),
        );
        let (observation, _) = observation?;
        trust?;
        let now = super::unix_seconds().ok_or(EvidenceUnavailable::new("clock", "unavailable"))?;
        root.compose_observed_fresh_admission(character, holder, subject, observation, now)
            .await
            .map_err(|error| EvidenceUnavailable::durability("compose", &error))
    }

    async fn share_trust(
        &self,
        root: &DurabilityRoot,
        custody: &NodeIncarnationProof,
        key_id: &str,
    ) -> Result<(), EvidenceUnavailable> {
        let request = Request::Trust {
            recovery: false,
            key_id,
            key_purpose: FRESH_KEY_PURPOSE,
        };
        self.trust
            .read_once(key_id, async || {
                self.fetch_and_accept(root, custody, &request, Operation::ReadFreshSigningTrustV1)
                    .await
            })
            .await
    }

    /// Fetches the Recovery V2 account security and the recovery signing trust of
    /// `key_id` into S2 custody, for a same-session recovery decision (FND-04B §20).
    pub async fn refresh_recovery(
        &self,
        root: &DurabilityRoot,
        custody: &NodeIncarnationProof,
        account_id: &str,
        key_id: &str,
    ) -> Result<(), EvidenceUnavailable> {
        self.refresh_recovery_account(root, custody, account_id)
            .await?;
        let trust = Request::Trust {
            recovery: true,
            key_id,
            key_purpose: RECOVERY_PURPOSE,
        };
        self.fetch_and_accept(root, custody, &trust, Operation::ReadRecoverySigningTrustV2)
            .await
            .map(|_| ())
    }

    pub(super) async fn refresh_recovery_account(
        &self,
        root: &DurabilityRoot,
        custody: &NodeIncarnationProof,
        account_id: &str,
    ) -> Result<(), EvidenceUnavailable> {
        let account = Request::Account {
            recovery: true,
            account_id,
            purpose: ACCOUNT_PURPOSE,
            scope: RECOVERY_PURPOSE,
        };
        let _lane = self.accounts.enter(account_id).await?;
        self.fetch_and_accept(
            root,
            custody,
            &account,
            Operation::ReadRecoveryAccountSecurityV2,
        )
        .await
        .map(|_| ())
    }

    async fn fetch_and_accept(
        &self,
        root: &DurabilityRoot,
        custody: &NodeIncarnationProof,
        request: &Request<'_>,
        operation: Operation,
    ) -> Result<shared_trust::TrustedKey, EvidenceUnavailable> {
        let (observation, key) = self.observe(request, operation).await?;
        root.accept_native_source_observation(custody, observation)
            .await
            .map_err(|error| EvidenceUnavailable::durability("accept", &error))?;
        Ok(key)
    }

    /// One exchange with Platform, and the public key if it answered about a trusted key. Its
    /// source slot is free again when this returns.
    async fn observe(
        &self,
        request: &Request<'_>,
        operation: Operation,
    ) -> Result<(SourceObservation, shared_trust::TrustedKey), EvidenceUnavailable> {
        let mut permit = self.activate().await?;
        let encoded =
            encode_request(request).map_err(|_| EvidenceUnavailable::new("encode", "request"))?;
        let raw = http1_mtls::exchange(&self.descriptor, operation, &encoded, &mut permit)
            .await
            .map_err(EvidenceUnavailable::from)?;
        let observation = match decode_response(request, self.descriptor.source_authority(), &raw) {
            Ok(Response::Observed(observation)) => observation,
            Ok(response) => {
                return Err(EvidenceUnavailable::new(
                    "response",
                    response_cause(&response),
                ));
            }
            Err(_) => return Err(EvidenceUnavailable::new("response", "undecodable")),
        };
        let key = match observation.facts {
            Facts::Trust {
                trusted: true,
                public_key,
            } => Some(public_key),
            _ => None,
        };
        PublicationBinding {
            source_authority: self.descriptor.source_authority().into(),
            subject: match request {
                Request::Account {
                    recovery: false,
                    account_id,
                    ..
                } => BindingSubject::Account((*account_id).into()),
                Request::Account {
                    recovery: true,
                    account_id,
                    ..
                } => BindingSubject::RecoveryAccount((*account_id).into()),
                Request::Trust {
                    recovery: false,
                    key_id,
                    ..
                } => BindingSubject::FreshTrust((*key_id).into()),
                Request::Trust {
                    recovery: true,
                    key_id,
                    ..
                } => BindingSubject::RecoveryTrust((*key_id).into()),
            },
            source_revision: observation.source_revision,
            decision_identity: observation.decision_identity.as_str().into(),
            observed_at: observation.source_observed_at,
            semantic_facts: raw,
        }
        .observation()
        .map(|observation| (observation, key))
        .ok_or(EvidenceUnavailable::new("binding", "observation"))
    }

    /// Boot reconciliation (OPS-NODE-BOOT-01 D3 step 4): replays every publication slot that an
    /// earlier release left occupied, by its fixed identity. This release occupies none. Returns
    /// the number of slots still retained.
    pub async fn reconcile_retained(
        &self,
        root: &DurabilityRoot,
        custody: &NodeIncarnationProof,
    ) -> Result<usize, EvidenceUnavailable> {
        reconcile_pending_publications(root, custody).await
    }

    async fn activate(&self) -> Result<QueuePermit<'_>, EvidenceUnavailable> {
        let mut permit = self
            .capacity
            .try_queue()
            .map_err(|_| EvidenceUnavailable::new("activate", "queue_full"))?;
        // Inside a join its deadline ends the wait earlier.
        super::connection::join_leaf_wait(Duration::ZERO, permit.activate())
            .await
            .ok_or(EvidenceUnavailable::new("activate", "join_deadline"))?
            .map_err(|_| EvidenceUnavailable::new("activate", "no_active_slot"))?;
        Ok(permit)
    }
}

const fn account_request(account_id: &str) -> Request<'_> {
    Request::Account {
        recovery: false,
        account_id,
        purpose: ACCOUNT_PURPOSE,
        scope: ACCOUNT_SCOPE,
    }
}

/// Replays every retained publication through the idempotent acceptance and
/// releases its slot on a definite outcome. A slot whose binding cannot be read
/// back, or whose outcome is still unknown, stays occupied.
async fn reconcile_pending_publications(
    root: &DurabilityRoot,
    custody: &NodeIncarnationProof,
) -> Result<usize, EvidenceUnavailable> {
    let pending = root
        .pending_native_source_publications(custody)
        .await
        .map_err(|error| EvidenceUnavailable::durability("pending", &error))?;
    let mut retained = 0;
    for publication in pending {
        let Some(observation) = PublicationBinding::decode(&publication.operation_binding)
            .and_then(|binding| binding.observation())
        else {
            retained += 1;
            continue;
        };
        let outcome = root
            .accept_native_source_observation(custody, observation)
            .await;
        if outcome_is_ambiguous(&outcome) {
            retained += 1;
            continue;
        }
        let cleared = root
            .clear_native_source_publication(
                custody,
                publication.slot_id,
                publication.operation_binding,
            )
            .await;
        if cleared.is_err() {
            retained += 1;
        }
    }
    Ok(retained)
}

/// A committed outcome is definite only when the store says so: an unknown
/// commit or an expired pass may have landed and keeps its slot.
fn outcome_is_ambiguous(outcome: &Result<(), DurabilityError>) -> bool {
    matches!(
        outcome,
        Err(DurabilityError::CommitOutcomeUnknown
            | DurabilityError::RootPassDeadlineExceeded
            | DurabilityError::RootTaskFailed)
    )
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum BindingSubject {
    Account(String),
    FreshTrust(String),
    RecoveryAccount(String),
    RecoveryTrust(String),
}

/// The exact immutable observation. A slot an earlier release left occupied
/// holds it encoded, enough to replay the idempotent acceptance.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PublicationBinding {
    source_authority: String,
    subject: BindingSubject,
    source_revision: u64,
    decision_identity: String,
    observed_at: i64,
    semantic_facts: Vec<u8>,
}

impl PublicationBinding {
    /// The form earlier releases stored in a slot.
    #[cfg(test)]
    fn encode(&self) -> Option<Vec<u8>> {
        let (kind, id) = match &self.subject {
            BindingSubject::Account(id) => ("account", id),
            BindingSubject::FreshTrust(id) => ("fresh_trust", id),
            BindingSubject::RecoveryAccount(id) => ("recovery_account", id),
            BindingSubject::RecoveryTrust(id) => ("recovery_trust", id),
        };
        serde_json::to_vec(&serde_json::json!({
            "v": 1,
            "authority": self.source_authority,
            "kind": kind,
            "id": id,
            "revision": self.source_revision.to_string(),
            "decision": self.decision_identity,
            "observed_at": self.observed_at,
            "facts": STANDARD.encode(&self.semantic_facts),
        }))
        .ok()
    }

    /// Read back a retained checkpoint for reconciliation.
    pub fn decode(bytes: &[u8]) -> Option<Self> {
        let value: serde_json::Value = serde_json::from_slice(bytes).ok()?;
        let object = value.as_object()?;
        if object.len() != 8 || object.get("v")?.as_u64()? != 1 {
            return None;
        }
        let text = |key: &str| object.get(key)?.as_str().map(str::to_owned);
        let id = text("id")?;
        let subject = match object.get("kind")?.as_str()? {
            "account" => BindingSubject::Account(id),
            "fresh_trust" => BindingSubject::FreshTrust(id),
            "recovery_account" => BindingSubject::RecoveryAccount(id),
            "recovery_trust" => BindingSubject::RecoveryTrust(id),
            _ => return None,
        };
        Some(Self {
            source_authority: text("authority")?,
            subject,
            source_revision: text("revision")?.parse().ok()?,
            decision_identity: text("decision")?,
            observed_at: object.get("observed_at")?.as_i64()?,
            semantic_facts: STANDARD.decode(object.get("facts")?.as_str()?).ok()?,
        })
    }

    /// The observation submitted for this binding, rebuilt identically on replay.
    pub fn observation(&self) -> Option<SourceObservation> {
        let (operation, subject) = match &self.subject {
            BindingSubject::Account(id) => (
                NativeSourceOperation::ReadAccountSecurityV1,
                NativeSourceSubject::account_security(id.clone()).ok()?,
            ),
            BindingSubject::FreshTrust(id) => (
                NativeSourceOperation::ReadFreshSigningTrustV1,
                NativeSourceSubject::signing_trust(
                    FRESH_ISSUER,
                    FRESH_PROFILE,
                    FRESH_KEY_PURPOSE,
                    id.clone(),
                )
                .ok()?,
            ),
            BindingSubject::RecoveryAccount(id) => (
                NativeSourceOperation::ReadRecoveryAccountSecurityV2,
                NativeSourceSubject::account_security(id.clone()).ok()?,
            ),
            BindingSubject::RecoveryTrust(id) => (
                NativeSourceOperation::ReadRecoverySigningTrustV2,
                NativeSourceSubject::signing_trust(
                    RECOVERY_ISSUER,
                    RECOVERY_PROFILE,
                    RECOVERY_PURPOSE,
                    id.clone(),
                )
                .ok()?,
            ),
        };
        Some(SourceObservation {
            source_authority: self.source_authority.clone(),
            operation,
            subject,
            source_revision: self.source_revision,
            decision_identity: self.decision_identity.clone(),
            observed_at: self.observed_at,
            semantic_facts: self.semantic_facts.clone(),
        })
    }
}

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
