//! WP5 S3-B: sealed composition of the real fresh-admission owners.
//!
//! Every fact the Foundation fresh-admission verifier consumes comes from an
//! owning durable source, never from a caller-supplied claim:
//!
//! - Platform account security and fresh signing trust: the S2 native-source
//!   floor of the account and the newest observation of the signing key.
//!   `SourceObservation::semantic_facts` holds the exact authenticated
//!   S1 response body, which is re-decoded here with the exact S1 decoder
//!   against the registered source authority and the request binding;
//! - Character owner/world/lifecycle: #414 Character Authority;
//! - Channel runtime ownership/readiness: the #415 assignment plus the
//!   holder-attested Runtime guard.
//!
//! [`DurabilityRoot::publish_fresh_admission_sources`] publishes the Account,
//! SigningTrust and Character admission guards from those owners under the S2
//! custody fence. [`DurabilityRoot::compose_fresh_admission`] then returns a
//! sealed, already-resolved snapshot for the current assigned Channel holder;
//! it implements the Foundation source traits without database waits. The
//! durable commit (`DurabilityRoot::commit_composed_fresh_admission`) re-locks every guard, so a
//! snapshot never outlives a concurrent owner change. All logins share the
//! signing trust, so a newer observation of it that says the same is no change.

use super::admission_authority_guards::{
    AdmissionGuardStore, GuardPublicationDisposition, RowLock, encode_guard,
};
use super::character_authority::{
    CharacterAuthorityRecord, ReconciledCharacterAuthority, load_current_character,
};
use super::db::{
    begin_semantic_transaction, commit_semantic_transaction, lock_admission_relations,
};
use super::fresh_admission::{
    CurrentCapabilityCheck, FreshAdmissionCheck, FreshAdmissionDecision, FreshAdmissionStore,
    FreshReconciliation, OwnerRevalidation,
};
use super::native_admission_source::{
    NativeSourceOperation, NativeSourceSubject, SourceObservation, TrustLock, accept_locked,
    lock_fresh_trust, require_custody, valid_observation,
};
use super::runtime_scope_assignment::{
    AssignmentState, NodeIncarnationProof, channel_scope, load_assignment,
    prove_current_incarnation, require_history_matches_high_water, scope_key, writer_high_water,
};
use super::{DurabilityError, DurabilityRoot, MAX_ADMISSION_GUARD_BYTES};
use crate::admission_evidence::{Facts, Request, Response, decode_response};
use crate::character_recovery_fence::CharacterRecoveryFenceV1;
use crate::durability::db::commit_semantic_read;
use crate::foundation::admission_authority_publication::{
    AdmissionAuthorityGuardKeyV1, AdmissionAuthorityGuardStateV1,
    AdmissionAuthorityOwningPublisherV1, AdmissionAuthorityPublicationChangeV1,
    AdmissionAuthorityPublicationCurrentSourceV1, AdmissionAuthorityPublicationErrorV1,
    AdmissionAuthorityPublicationV1, AdmissionClaimOwningSourceV1,
    AdmissionClaimTransitionEvidenceV1, AdmissionPublicationPreconditionV1,
    AdmissionPublicationPurposeV1, AdmissionPublicationSourceV1, guard_row_still_holds,
};
use crate::foundation::fnd04_verifier::{
    FreshAccountSecurityObservationV1, FreshCurrentEvidence, FreshDurabilityCurrentSourceV1,
    FreshDurabilityEvidenceSourceV1, FreshEvidenceProvenanceV1, FreshEvidencePurposeV1,
    FreshPublishedCurrentObservationV1, FreshSigningTrustObservationV1, fresh_source_sealed,
};
use crate::foundation::fresh_admission_durability::FreshAdmissionAuditBindingV1;
use crate::foundation::fresh_admission_durability::{
    FreshAdmissionCommitRequestV1, FreshAdmissionDurableOutcomeV1,
};
use crate::foundation::{
    ChannelId, CharacterId, Fnd04ConsumerError, Fnd04EvidenceError, Fnd04EvidenceScope,
    PRE_ADMISSION_PROFILE, RuntimeScopeRefV1, WorldId,
};
use sqlx::postgres::PgRow;
use sqlx::{Postgres, Row, Transaction};

type Result<T> = std::result::Result<T, DurabilityError>;

/// Game-owned publisher identity for the Account and Character admission
/// guards. SigningTrust guards keep the Platform source identity itself.
pub const COMPOSITION_SOURCE_AUTHORITY: &str = "game:wp5-fresh-admission-composition";
const FRESH_ISSUER: &str = "urn:oteryn:platform:game-admission";
const FRESH_KEY_PURPOSE: &str = "fresh_admission";
const ACCOUNT_PURPOSE: &str = "platform_security";
const ACCOUNT_SCOPE: &str = "fresh_admission";

/// One fresh-admission subject: the Platform account, its Game Character, the
/// target Channel and the fresh signing key named by the grant header.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FreshAdmissionSubject {
    pub account_id: String,
    pub character_id: CharacterId,
    pub world_id: WorldId,
    pub channel_id: ChannelId,
    pub signing_key_id: String,
}

impl FreshAdmissionSubject {
    fn runtime_scope(&self) -> RuntimeScopeRefV1 {
        RuntimeScopeRefV1::channel(self.world_id, self.channel_id)
    }

    fn keys(&self) -> [AdmissionAuthorityGuardKeyV1; 4] {
        [
            AdmissionAuthorityGuardKeyV1::Account {
                account_id: self.account_id.clone(),
            },
            AdmissionAuthorityGuardKeyV1::Character(self.character_id),
            AdmissionAuthorityGuardKeyV1::Runtime(self.runtime_scope()),
            trust_key(&self.signing_key_id),
        ]
    }
}

fn trust_key(key_id: &str) -> AdmissionAuthorityGuardKeyV1 {
    AdmissionAuthorityGuardKeyV1::SigningTrust {
        key_id: key_id.into(),
        profile: PRE_ADMISSION_PROFILE.into(),
    }
}

/// Decoded current S2 floor for one fresh-admission operation.
#[derive(Debug, Clone, PartialEq, Eq)]
struct SourceFloor {
    source_authority: String,
    source_revision: u64,
    decision_identity: String,
    observed_at: i64,
    clock_uncertainty_seconds: u64,
    facts: Facts,
}

fn length_bound_tuple(prefix: &str, values: &[&str]) -> String {
    let mut result = String::from(prefix);
    for value in values {
        result.push(':');
        result.push_str(&value.len().to_string());
        result.push(':');
        result.push_str(value);
    }
    result
}

/// The registered source authority. The registration row is held `FOR SHARE`
/// until commit, so neither the custody nor the descriptor moves before that. An
/// earlier release accepts only under `FOR UPDATE` on it, so it waits as well.
async fn registered_source(tx: &mut Transaction<'_, Postgres>) -> Result<String> {
    sqlx::query_scalar(
        "SELECT source_authority FROM game_durability_native_source_registration WHERE registration_id = 1 FOR SHARE",
    )
    .fetch_optional(&mut **tx)
    .await?
    .ok_or(DurabilityError::Unavailable)
}

/// Re-decode the exact stored response body of one observation. Any mismatch
/// between the stored metadata and the decoded body fails closed.
fn decode_floor(row: &PgRow, request: &Request<'_>, registered: String) -> Result<SourceFloor> {
    let invalid = |_| DurabilityError::InvalidStoredState;
    let revision: u64 = row
        .try_get::<String, _>(0)
        .map_err(invalid)?
        .parse()
        .map_err(|_| DurabilityError::InvalidStoredState)?;
    let decision: String = row.try_get(1).map_err(invalid)?;
    let observed_at: i64 = row.try_get(2).map_err(invalid)?;
    let body: Vec<u8> = row.try_get(3).map_err(invalid)?;
    let Ok(Response::Observed(observation)) = decode_response(request, &registered, &body) else {
        return Err(DurabilityError::InvalidStoredState);
    };
    if observation.source_authority.as_str() != registered
        || observation.source_revision != revision
        || observation.decision_identity.as_str() != decision
        || observation.source_observed_at != observed_at
    {
        return Err(DurabilityError::InvalidStoredState);
    }
    Ok(SourceFloor {
        source_authority: registered,
        source_revision: revision,
        decision_identity: decision,
        observed_at,
        clock_uncertainty_seconds: observation.clock_uncertainty_seconds,
        facts: observation.facts,
    })
}

/// The current S2 floor of one account, held until commit.
async fn account_floor(
    tx: &mut Transaction<'_, Postgres>,
    account_id: &str,
) -> Result<Option<SourceFloor>> {
    let request = Request::Account {
        recovery: false,
        account_id,
        purpose: ACCOUNT_PURPOSE,
        scope: ACCOUNT_SCOPE,
    };
    let registered = registered_source(tx).await?;
    sqlx::query(
        "SELECT source_revision::text, decision_identity, observed_at, semantic_facts \
         FROM game_durability_native_source_floors \
         WHERE registration_id = 1 AND source_authority = $1 AND floor_subject = $2 \
           AND signing_key_id IS NULL FOR SHARE",
    )
    .bind(&registered)
    .bind(format!("account:{account_id}"))
    .fetch_optional(&mut **tx)
    .await?
    .map(|row| decode_floor(&row, &request, registered))
    .transpose()
}

/// The newest observation of one signing key. Migration 5212 gives this search
/// its index, so an unknown key costs one step and not a walk of the history. The
/// order names the table: a bare `source_revision` is the text of the output column,
/// which puts 9 after 10 and cannot use the index.
const NEWEST_TRUST_OBSERVATION: &str = "SELECT source_revision::text, decision_identity, observed_at, semantic_facts \
     FROM game_durability_native_source_observation_history AS history \
     WHERE registration_id = 1 AND source_authority = $1 AND floor_subject = $2 \
       AND signing_key_id = $3 \
     ORDER BY history.source_revision DESC LIMIT 1";

/// The current fresh signing trust of one key. The floor row is shared by all
/// keys of the set and holds only the last observed one, so during a key change
/// logins with the old and the new key would push each other out of it. The
/// history holds the newest observation of each key. The caller holds the trust
/// lock, so no newer one can appear before its commit.
async fn trust_floor(
    tx: &mut Transaction<'_, Postgres>,
    key_id: &str,
) -> Result<Option<SourceFloor>> {
    let request = Request::Trust {
        recovery: false,
        key_id,
        key_purpose: FRESH_KEY_PURPOSE,
    };
    let subject = length_bound_tuple(
        "trust",
        &[FRESH_ISSUER, PRE_ADMISSION_PROFILE, FRESH_KEY_PURPOSE],
    );
    let registered = registered_source(tx).await?;
    sqlx::query(NEWEST_TRUST_OBSERVATION)
        .bind(&registered)
        .bind(subject)
        .bind(key_id)
        .fetch_optional(&mut **tx)
        .await?
        .map(|row| decode_floor(&row, &request, registered))
        .transpose()
}

fn security_observation(
    account_id: &str,
    floor: &SourceFloor,
    publication_revision: u64,
) -> Result<FreshAccountSecurityObservationV1> {
    let Facts::Account {
        allowed,
        minimum_valid_generation,
    } = floor.facts
    else {
        return Err(DurabilityError::InvalidStoredState);
    };
    Ok(FreshAccountSecurityObservationV1 {
        account_id: account_id.into(),
        minimum_generation: minimum_valid_generation,
        allowed,
        provenance: FreshEvidenceProvenanceV1 {
            source_authority: floor.source_authority.clone(),
            purpose: FreshEvidencePurposeV1::PlatformSecurity,
            scope: Fnd04EvidenceScope::FreshAdmission,
            source_revision: floor.source_revision,
            accepted_source_revision: floor.source_revision,
            decision_identity: floor.decision_identity.clone(),
            accepted_decision_identity: floor.decision_identity.clone(),
            source_observed_at: floor.observed_at,
            clock_uncertainty_seconds: floor.clock_uncertainty_seconds,
            publication_revision,
        },
    })
}

fn next_revision(value: u64) -> Result<u64> {
    value
        .checked_add(1)
        .ok_or(DurabilityError::InvalidStoredState)
}

fn successor_precondition(
    current: Option<&AdmissionAuthorityPublicationChangeV1>,
) -> Result<(AdmissionPublicationPreconditionV1, u64)> {
    Ok(match current {
        None => (
            AdmissionPublicationPreconditionV1::Bootstrap {
                restored_publication_high_water: Some(0),
            },
            1,
        ),
        Some(current) => (
            AdmissionPublicationPreconditionV1::CompareAndSet {
                expected_publication_revision: current.publication_revision,
            },
            next_revision(current.publication_revision)?,
        ),
    })
}

fn composition_source(
    purpose: AdmissionPublicationPurposeV1,
    current: Option<&AdmissionAuthorityPublicationChangeV1>,
    decision: &str,
    now: i64,
) -> Result<AdmissionPublicationSourceV1> {
    let source_revision = match current {
        None => 1,
        Some(current) if current.source.authority == COMPOSITION_SOURCE_AUTHORITY => {
            next_revision(current.source.source_revision)?
        }
        // Another publisher owns this guard; never impersonate it.
        Some(_) => return Err(DurabilityError::Unavailable),
    };
    Ok(AdmissionPublicationSourceV1 {
        authority: COMPOSITION_SOURCE_AUTHORITY.into(),
        purpose,
        source_revision,
        decision_identity: format!("{decision}:{source_revision}"),
        source_observed_at: now.max(current.map_or(0, |current| current.source.source_observed_at)),
        clock_uncertainty_seconds: 0,
    })
}

/// Sealed in-crate publisher registration for the resolved owner changes.
struct Resolved(Vec<AdmissionAuthorityPublicationChangeV1>);
impl fresh_source_sealed::Sealed for Resolved {}
impl AdmissionAuthorityOwningPublisherV1 for Resolved {
    fn resolve_publication(
        &self,
        _now: i64,
    ) -> std::result::Result<
        Vec<AdmissionAuthorityPublicationChangeV1>,
        AdmissionAuthorityPublicationErrorV1,
    > {
        Ok(self.0.clone())
    }
}

/// Rebind an offline Character after the service locks its portfolio and root.
pub(super) async fn rebind_offline_world(
    tx: &mut Transaction<'_, Postgres>,
    root: &DurabilityRoot,
    account: &str,
    character: &str,
    worlds: (&str, &str),
    now: i64,
) -> Result<()> {
    use super::character_authority::uuid_text;
    let character = CharacterId::decode(&uuid_text(character)?)
        .map_err(|_| DurabilityError::InvalidStoredState)?;
    let (from, to) = worlds;
    let from =
        WorldId::decode(&uuid_text(from)?).map_err(|_| DurabilityError::InvalidStoredState)?;
    let to = WorldId::decode(&uuid_text(to)?).map_err(|_| DurabilityError::InvalidStoredState)?;
    let key = AdmissionAuthorityGuardKeyV1::Character(character);
    let store = AdmissionGuardStore::from_root(root.clone());
    let Some(old) = store.load_locked(tx, &key).await? else {
        // An uninitialized guard will bootstrap from the new root at admission.
        return Ok(());
    };
    let AdmissionAuthorityGuardStateV1::Character {
        account_id,
        world_id,
        eligible,
        lease_generation,
        holder: None,
    } = &old.state
    else {
        return Err(DurabilityError::Unavailable);
    };
    if account_id != account || *world_id != from {
        return Err(DurabilityError::Unavailable);
    }
    let (precondition, publication_revision) = successor_precondition(Some(&old))?;
    let change = AdmissionAuthorityPublicationChangeV1 {
        key,
        precondition,
        publication_revision,
        source: composition_source(old.source.purpose, Some(&old), "world-transfer", now)?,
        state: AdmissionAuthorityGuardStateV1::Character {
            account_id: account.to_owned(),
            world_id: to,
            eligible: *eligible,
            lease_generation: next_revision(*lease_generation)?,
            holder: None,
        },
    };
    let prepared = AdmissionAuthorityPublicationV1::prepare(
        &Resolved(vec![change]),
        now.max(old.source.source_observed_at),
    )
    .map_err(|_| DurabilityError::Unavailable)?;
    let current = [Some(old)];
    if !store
        .successor_history_available(tx, prepared.changes(), &current)
        .await?
    {
        return Err(DurabilityError::Unavailable);
    }
    let encoded = encode_guard(&prepared.changes()[0], MAX_ADMISSION_GUARD_BYTES)?;
    store
        .persist_locked(tx, prepared.changes(), &current, &[encoded])
        .await
}

/// HOUSE-TRANSFER-1: move the existing composition-owned claims after the
/// transfer's source/destination fences have been proven in this transaction.
/// This preserves the publisher, CAS, encoded mirrors and immutable history.
pub(super) async fn transfer_claims_in_transaction(
    tx: &mut Transaction<'_, Postgres>,
    root: &DurabilityRoot,
    account: &str,
    character: CharacterId,
    sessions: (
        crate::foundation::GameSessionId,
        crate::foundation::GameSessionId,
    ),
    lease: u64,
    now: i64,
) -> Result<()> {
    transfer_scope_claims_in_transaction(
        tx,
        root,
        ScopeClaimTransfer {
            account,
            character,
            source: sessions.0,
            destination: sessions.1,
            lease,
            decision: "house-transfer",
        },
        now,
    )
    .await
}

pub(super) async fn transfer_activity_claims_in_transaction(
    tx: &mut Transaction<'_, Postgres>,
    root: &DurabilityRoot,
    account: &str,
    character: CharacterId,
    sessions: (
        crate::foundation::GameSessionId,
        crate::foundation::GameSessionId,
    ),
    lease: u64,
    now: i64,
) -> Result<()> {
    transfer_scope_claims_in_transaction(
        tx,
        root,
        ScopeClaimTransfer {
            account,
            character,
            source: sessions.0,
            destination: sessions.1,
            lease,
            decision: "activity-transfer",
        },
        now,
    )
    .await
}

/// One existing publisher's Account/Character claim transition between sessions.
struct ScopeClaimTransfer<'a> {
    account: &'a str,
    character: CharacterId,
    source: crate::foundation::GameSessionId,
    destination: crate::foundation::GameSessionId,
    lease: u64,
    decision: &'static str,
}

async fn transfer_scope_claims_in_transaction(
    tx: &mut Transaction<'_, Postgres>,
    root: &DurabilityRoot,
    transfer: ScopeClaimTransfer<'_>,
    now: i64,
) -> Result<()> {
    let ScopeClaimTransfer {
        account,
        character,
        source,
        destination,
        lease,
        decision,
    } = transfer;
    let store = AdmissionGuardStore::from_root(root.clone());
    let mut current = Vec::with_capacity(2);
    let mut changes = Vec::with_capacity(2);
    for key in [
        AdmissionAuthorityGuardKeyV1::Account {
            account_id: account.to_owned(),
        },
        AdmissionAuthorityGuardKeyV1::Character(character),
    ] {
        let old = store
            .load_locked(tx, &key)
            .await?
            .ok_or(DurabilityError::Unavailable)?;
        let mut next = old.clone();
        let (precondition, revision) = successor_precondition(Some(&old))?;
        next.precondition = precondition;
        next.publication_revision = revision;
        next.source = composition_source(old.source.purpose, Some(&old), decision, now)?;
        match &mut next.state {
            AdmissionAuthorityGuardStateV1::Account { security, presence }
                if *presence == Some((character, source)) =>
            {
                *presence = Some((character, destination));
                let floor = account_floor(tx, account)
                    .await?
                    .ok_or(DurabilityError::Unavailable)?;
                let current_security = security_observation(account, &floor, revision)?;
                if !security.allowed
                    || !current_security.allowed
                    || current_security.minimum_generation != security.minimum_generation
                {
                    return Err(DurabilityError::Unavailable);
                }
                *security = current_security;
            }
            AdmissionAuthorityGuardStateV1::Character {
                holder,
                lease_generation,
                eligible,
                ..
            } if *holder == Some(source)
                && *eligible
                && lease_generation.checked_add(1) == Some(lease) =>
            {
                *holder = Some(destination);
                *lease_generation = lease;
            }
            _ => return Err(DurabilityError::Unavailable),
        }
        current.push(Some(old));
        changes.push(next);
    }
    let request = AdmissionAuthorityPublicationV1::prepare_house_transfer(
        &Resolved(changes),
        &current,
        character,
        (source, destination),
        now,
    )
    .map_err(|_| DurabilityError::Unavailable)?;
    if !store
        .successor_history_available(tx, request.changes(), &current)
        .await?
    {
        return Err(DurabilityError::Unavailable);
    }
    let encoded = request
        .changes()
        .iter()
        .map(|change| encode_guard(change, MAX_ADMISSION_GUARD_BYTES))
        .collect::<Result<Vec<_>>>()?;
    store
        .persist_locked(tx, request.changes(), &current, &encoded)
        .await
}

/// The SigningTrust guard change for `trust`, or none when the guard already
/// carries that observation.
fn trust_change(
    key: AdmissionAuthorityGuardKeyV1,
    trust: SourceFloor,
    prior: Option<&AdmissionAuthorityPublicationChangeV1>,
) -> Result<Option<AdmissionAuthorityPublicationChangeV1>> {
    let Facts::Trust {
        trusted,
        public_key,
    } = trust.facts
    else {
        return Err(DurabilityError::InvalidStoredState);
    };
    if prior.is_some_and(|prior| {
        prior.source.authority == trust.source_authority
            && prior.source.source_revision == trust.source_revision
    }) {
        return Ok(None);
    }
    let (precondition, publication_revision) = successor_precondition(prior)?;
    Ok(Some(AdmissionAuthorityPublicationChangeV1 {
        key,
        // The fixed fresh-trust guard carries the Platform provenance itself;
        // the verifier binds it exactly.
        source: AdmissionPublicationSourceV1 {
            authority: trust.source_authority,
            purpose: AdmissionPublicationPurposeV1::FixedFreshSigningTrust,
            source_revision: trust.source_revision,
            decision_identity: trust.decision_identity,
            source_observed_at: trust.observed_at,
            clock_uncertainty_seconds: trust.clock_uncertainty_seconds,
        },
        precondition,
        publication_revision,
        state: AdmissionAuthorityGuardStateV1::SigningTrust {
            public_key,
            trusted,
        },
    }))
}

/// Persist prepared guard changes under the relation locks. `None` means that
/// the changes are not admissible at `now`; nothing is written then, nor for
/// any disposition other than `Applied`.
async fn persist_publication(
    tx: &mut Transaction<'_, Postgres>,
    store: &AdmissionGuardStore,
    changes: Vec<AdmissionAuthorityPublicationChangeV1>,
    current: &[Option<AdmissionAuthorityPublicationChangeV1>],
    now: i64,
) -> Result<Option<GuardPublicationDisposition>> {
    let Ok(request) = AdmissionAuthorityPublicationV1::prepare(&Resolved(changes), now) else {
        return Ok(None);
    };
    if let Err(error) = request.validate_locked(current) {
        return Ok(Some(
            if error == AdmissionAuthorityPublicationErrorV1::Stale {
                GuardPublicationDisposition::Stale
            } else {
                GuardPublicationDisposition::Conflict
            },
        ));
    }
    if !store
        .successor_history_available(tx, request.changes(), current)
        .await?
    {
        return Ok(Some(GuardPublicationDisposition::Conflict));
    }
    let encoded: Vec<_> = request
        .changes()
        .iter()
        .map(|change| encode_guard(change, MAX_ADMISSION_GUARD_BYTES))
        .collect::<Result<_>>()?;
    store
        .persist_locked(tx, request.changes(), current, &encoded)
        .await?;
    Ok(Some(GuardPublicationDisposition::Applied))
}

/// Publish the SigningTrust guard of `key_id` in the transaction that accepted
/// its observation, so no login ever sees the one without the other. The caller
/// holds the admission relation locks, the exclusive trust lock and the custody.
///
/// An observation that cannot become a guard, for example one replayed after its
/// five seconds, leaves the guard behind. The observation itself must still be
/// kept, because it may be a revocation. Composition requires the two to agree,
/// so logins with that key are refused until the guard is published: the login's own
/// publication tries the same observation again with the node clock, so a Platform
/// clock slightly ahead heals without a newer observation.
pub(super) async fn publish_accepted_trust(
    tx: &mut Transaction<'_, Postgres>,
    root: DurabilityRoot,
    key_id: &str,
) -> Result<()> {
    let trust = match trust_floor(tx, key_id).await {
        Ok(Some(trust)) => trust,
        Ok(None) | Err(DurabilityError::InvalidStoredState) => return Ok(()),
        Err(error) => return Err(error),
    };
    let store = AdmissionGuardStore::from_root(root);
    let key = trust_key(key_id);
    let prior = store.load_row_locked(tx, &key, RowLock::Update).await?;
    let Some(change) = trust_change(key, trust, prior.as_ref())? else {
        return Ok(());
    };
    let now = sqlx::query_scalar("SELECT floor(extract(epoch FROM clock_timestamp()))::bigint")
        .fetch_one(&mut **tx)
        .await?;
    persist_publication(tx, &store, vec![change], &[prior], now).await?;
    Ok(())
}

type Guard = AdmissionAuthorityPublicationChangeV1;

/// The rows of one subject, locked until commit.
struct SubjectRows {
    record: CharacterAuthorityRecord,
    account: Option<Guard>,
    character: Option<Guard>,
    runtime: Option<Guard>,
}

/// Lock and read the rows of `subject` that belong to it alone, then the ones it
/// shares with the Channel. The trust lock and the source rows come after them.
/// The caller holds the admission relation locks. `guards` is the lock of the
/// Account and the Character guard.
async fn lock_subject(
    tx: &mut Transaction<'_, Postgres>,
    store: &AdmissionGuardStore,
    recovery: &CharacterRecoveryFenceV1,
    holder: &NodeIncarnationProof,
    subject: &FreshAdmissionSubject,
    guards: RowLock,
) -> Result<SubjectRows> {
    let record = load_current_character(tx, recovery, *subject.character_id.as_bytes())
        .await?
        .ok_or(DurabilityError::Unavailable)?;
    if !owned_by(&record, subject) {
        return Err(DurabilityError::Unavailable);
    }
    let [account_key, character_key, runtime_key, _] = subject.keys();
    let account = store.load_row_locked(tx, &account_key, guards).await?;
    let character = store.load_row_locked(tx, &character_key, guards).await?;
    if !prove_current_incarnation(tx, holder).await? {
        return Err(DurabilityError::Unavailable);
    }
    // Whoever moves the assignment also writes this guard, so it holds both.
    let runtime = store
        .load_row_locked(tx, &runtime_key, RowLock::Share)
        .await?;
    Ok(SubjectRows {
        record,
        account,
        character,
        runtime,
    })
}

/// The S2 floors of one subject and the guard of its signing key.
struct SubjectSources {
    account: SourceFloor,
    trust: SourceFloor,
    trust_guard: Option<Guard>,
}

/// Read them under the trust lock `trust`, which the caller took after
/// [`lock_subject`].
async fn load_sources(
    tx: &mut Transaction<'_, Postgres>,
    store: &AdmissionGuardStore,
    subject: &FreshAdmissionSubject,
    trust: TrustLock,
) -> Result<SubjectSources> {
    let guard = match trust {
        TrustLock::Shared => RowLock::Share,
        TrustLock::Exclusive => RowLock::Update,
    };
    Ok(SubjectSources {
        account: account_floor(tx, &subject.account_id)
            .await?
            .ok_or(DurabilityError::Unavailable)?,
        trust: trust_floor(tx, &subject.signing_key_id)
            .await?
            .ok_or(DurabilityError::Unavailable)?,
        trust_guard: store
            .load_row_locked(tx, &trust_key(&subject.signing_key_id), guard)
            .await?,
    })
}

/// What a publication pass found out.
enum Published {
    Done(GuardPublicationDisposition),
    /// The guard of the signing key lags behind its floor, and this pass holds the
    /// trust lock only shared. Nothing was written; it runs again with the lock alone.
    TrustBehind,
}

/// Publish the Account, Character and SigningTrust guards of `subject` that lag
/// behind their owners, and keep `rows` and `sources` equal to what is stored. The
/// caller holds the custody and locked `rows` for update, and commits only for
/// `Applied` and `Existing`; nothing is written for another result.
async fn publish_subject_guards(
    tx: &mut Transaction<'_, Postgres>,
    store: &AdmissionGuardStore,
    subject: &FreshAdmissionSubject,
    rows: &mut SubjectRows,
    sources: &mut SubjectSources,
    trust_lock: TrustLock,
    now: i64,
) -> Result<Published> {
    let [account_key, character_key, _, trust_key] = subject.keys();
    let account = &sources.account;
    let mut changes = Vec::with_capacity(3);
    let mut current = Vec::with_capacity(3);

    let prior = rows.account.clone();
    let unchanged = matches!(
        prior.as_ref().map(|prior| &prior.state),
        Some(AdmissionAuthorityGuardStateV1::Account { security, .. })
            if security.provenance.source_authority == account.source_authority
                && security.provenance.source_revision == account.source_revision
    );
    if !unchanged {
        let presence = match prior.as_ref().map(|prior| &prior.state) {
            None => None,
            Some(AdmissionAuthorityGuardStateV1::Account { presence, .. }) => *presence,
            Some(_) => return Err(DurabilityError::InvalidStoredState),
        };
        let (precondition, publication_revision) = successor_precondition(prior.as_ref())?;
        changes.push(AdmissionAuthorityPublicationChangeV1 {
            key: account_key,
            source: composition_source(
                AdmissionPublicationPurposeV1::AccountSecurityAndPresence,
                prior.as_ref(),
                "account-security",
                now,
            )?,
            precondition,
            publication_revision,
            state: AdmissionAuthorityGuardStateV1::Account {
                security: security_observation(&subject.account_id, account, publication_revision)?,
                presence,
            },
        });
        current.push(prior);
    }

    match rows.character.as_ref().map(|prior| &prior.state) {
        None => {
            changes.push(AdmissionAuthorityPublicationChangeV1 {
                key: character_key,
                source: composition_source(
                    AdmissionPublicationPurposeV1::CharacterOwnershipAndLease,
                    None,
                    "character-authority",
                    now,
                )?,
                precondition: AdmissionPublicationPreconditionV1::Bootstrap {
                    restored_publication_high_water: Some(0),
                },
                publication_revision: 1,
                state: AdmissionAuthorityGuardStateV1::Character {
                    account_id: subject.account_id.clone(),
                    world_id: subject.world_id,
                    // Only an active (lifecycle 1) Character is loaded.
                    eligible: true,
                    lease_generation: 1,
                    holder: None,
                },
            });
            current.push(None);
        }
        // Ownership services must reconcile the guard before admission.
        Some(AdmissionAuthorityGuardStateV1::Character {
            account_id,
            world_id,
            ..
        }) if *account_id == subject.account_id && *world_id == subject.world_id => {}
        Some(_) => return Err(DurabilityError::InvalidStoredState),
    }

    let prior = sources.trust_guard.clone();
    if let Some(change) = trust_change(trust_key, sources.trust.clone(), prior.as_ref())? {
        if trust_lock == TrustLock::Shared {
            return Ok(Published::TrustBehind);
        }
        changes.push(change);
        current.push(prior);
    }

    if changes.is_empty() {
        return Ok(Published::Done(GuardPublicationDisposition::Existing));
    }
    let disposition = persist_publication(tx, store, changes.clone(), &current, now)
        .await?
        .ok_or(DurabilityError::Unavailable)?;
    if disposition == GuardPublicationDisposition::Applied {
        for change in changes {
            match change.key {
                AdmissionAuthorityGuardKeyV1::Account { .. } => rows.account = Some(change),
                AdmissionAuthorityGuardKeyV1::Character(_) => rows.character = Some(change),
                AdmissionAuthorityGuardKeyV1::Runtime(_) => rows.runtime = Some(change),
                AdmissionAuthorityGuardKeyV1::SigningTrust { .. } => {
                    sources.trust_guard = Some(change);
                }
            }
        }
    }
    Ok(Published::Done(disposition))
}

impl DurabilityRoot {
    /// Publish the Account (security), SigningTrust and Character admission
    /// guards for one subject from the real owners, under the S2 custody fence.
    /// Unchanged owner facts are not republished; a concurrent owner change
    /// makes the guard CAS reject rather than overwrite.
    pub async fn publish_fresh_admission_sources(
        &self,
        character: &ReconciledCharacterAuthority<'_, '_>,
        custody: &NodeIncarnationProof,
        subject: &FreshAdmissionSubject,
        now: i64,
    ) -> Result<GuardPublicationDisposition> {
        let recovery = character
            .record_for(self)
            .map_err(|_| DurabilityError::Unavailable)?;
        let custody = custody.clone();
        let subject = subject.clone();
        let root = self.clone();
        self.try_issue_semantic_pass()?
            .run(move |holder, deadline| {
                Box::pin(async move {
                    let mut tx = begin_semantic_transaction(holder, deadline).await?;
                    // One lock order everywhere: admission relations, then the
                    // S2 registration row (composition and commit read it
                    // `FOR SHARE` after the relation locks).
                    lock_admission_relations(&mut tx).await?;
                    let store = AdmissionGuardStore::from_root(root);
                    let mut rows = lock_subject(
                        &mut tx,
                        &store,
                        &recovery,
                        &custody,
                        &subject,
                        RowLock::Update,
                    )
                    .await?;
                    let trust = TrustLock::Exclusive;
                    lock_fresh_trust(&mut tx, trust).await?;
                    require_custody(&mut tx, &custody, RowLock::Share).await?;
                    let mut sources = load_sources(&mut tx, &store, &subject, trust).await?;
                    let Published::Done(disposition) = publish_subject_guards(
                        &mut tx,
                        &store,
                        &subject,
                        &mut rows,
                        &mut sources,
                        trust,
                        now,
                    )
                    .await?
                    else {
                        return Err(DurabilityError::Unavailable);
                    };
                    if matches!(
                        disposition,
                        GuardPublicationDisposition::Applied
                            | GuardPublicationDisposition::Existing
                    ) {
                        commit_semantic_transaction(tx, deadline).await?;
                    }
                    Ok(disposition)
                })
            })
            .await
    }

    /// Accept this login's own account observation, publish the guards that lag
    /// behind their owners and resolve the composition, all in one pass.
    ///
    /// The result is that of `accept_native_source_observation`,
    /// `publish_fresh_admission_sources` and `compose_fresh_admission` in a row.
    /// The observation may say that the account is no longer allowed, so it is
    /// kept even when the login cannot go on: the acceptance then runs alone.
    /// It is idempotent, which also settles a commit with an unknown result.
    pub async fn compose_observed_fresh_admission(
        &self,
        character: &ReconciledCharacterAuthority<'_, '_>,
        holder: &NodeIncarnationProof,
        subject: &FreshAdmissionSubject,
        observation: SourceObservation,
        now: i64,
    ) -> Result<ObservedFreshAdmission> {
        let own = NativeSourceSubject::account_security(subject.account_id.clone())?;
        if observation.operation != NativeSourceOperation::ReadAccountSecurityV1
            || observation.subject != own
            || !valid_observation(&observation)
        {
            return Err(DurabilityError::Unavailable);
        }
        let mut result = Ok(None);
        // The trust guard is normally published by the pass that accepted the trust, so the
        // second round, which holds up the other logins for its duration, is rare.
        for trust in [TrustLock::Shared, TrustLock::Exclusive] {
            result = self
                .observed_pass(character, holder, subject, observation.clone(), trust, now)
                .await;
            if !matches!(result, Ok(None)) {
                break;
            }
        }
        let result = result.and_then(|composed| composed.ok_or(DurabilityError::Unavailable));
        let submitted = match &result {
            Ok(ObservedFreshAdmission::Composed(_)) => false,
            Ok(ObservedFreshAdmission::NotPublished(_)) => true,
            // A busy holder ran nothing; the login asks again with a new observation.
            Err(error) => !error.is_holder_unavailable(),
        };
        if submitted {
            let _ = self
                .accept_native_source_observation(holder, observation)
                .await;
        }
        result
    }

    /// `None`: the trust guard lags and `trust` is not exclusive; nothing was written.
    async fn observed_pass(
        &self,
        character: &ReconciledCharacterAuthority<'_, '_>,
        holder: &NodeIncarnationProof,
        subject: &FreshAdmissionSubject,
        observation: SourceObservation,
        trust: TrustLock,
        now: i64,
    ) -> Result<Option<ObservedFreshAdmission>> {
        let recovery = character
            .record_for(self)
            .map_err(|_| DurabilityError::Unavailable)?;
        let holder = holder.clone();
        let subject = subject.clone();
        let root = self.clone();
        self.try_issue_semantic_pass()?
            .run(move |pass, deadline| {
                Box::pin(async move {
                    let mut tx = begin_semantic_transaction(pass, deadline).await?;
                    lock_admission_relations(&mut tx).await?;
                    let store = AdmissionGuardStore::from_root(root.clone());
                    let mut rows = lock_subject(
                        &mut tx,
                        &store,
                        &recovery,
                        &holder,
                        &subject,
                        RowLock::Update,
                    )
                    .await?;
                    lock_fresh_trust(&mut tx, trust).await?;
                    require_custody(&mut tx, &holder, RowLock::Share).await?;
                    accept_locked(&mut tx, root, &observation).await?;
                    let mut sources = load_sources(&mut tx, &store, &subject, trust).await?;
                    let Published::Done(disposition) = publish_subject_guards(
                        &mut tx,
                        &store,
                        &subject,
                        &mut rows,
                        &mut sources,
                        trust,
                        now,
                    )
                    .await?
                    else {
                        return Ok(None);
                    };
                    if !matches!(
                        disposition,
                        GuardPublicationDisposition::Applied
                            | GuardPublicationDisposition::Existing
                    ) {
                        return Ok(Some(ObservedFreshAdmission::NotPublished(disposition)));
                    }
                    let composition =
                        resolve_locked(&mut tx, &holder, subject, rows, sources).await?;
                    commit_semantic_transaction(tx, deadline).await?;
                    Ok(Some(ObservedFreshAdmission::Composed(Box::new(
                        composition,
                    ))))
                })
            })
            .await
    }

    /// Resolve the sealed fresh-admission composition for the current
    /// assigned Channel holder. Every published guard must equal the current
    /// owner facts (S2 floors, #414 Character, #415 assignment generation);
    /// otherwise the caller must republish first.
    pub async fn compose_fresh_admission(
        &self,
        character: &ReconciledCharacterAuthority<'_, '_>,
        holder: &NodeIncarnationProof,
        subject: &FreshAdmissionSubject,
    ) -> Result<FreshAdmissionComposition> {
        let recovery = character
            .record_for(self)
            .map_err(|_| DurabilityError::Unavailable)?;
        let holder = holder.clone();
        let subject = subject.clone();
        let root = self.clone();
        self.try_issue_semantic_pass()?
            .run(move |pass, deadline| {
                Box::pin(async move {
                    let mut tx = begin_semantic_transaction(pass, deadline).await?;
                    lock_admission_relations(&mut tx).await?;
                    let store = AdmissionGuardStore::from_root(root);
                    let composition = resolve_current(
                        &mut tx,
                        &store,
                        &recovery,
                        &holder,
                        subject,
                        RowLock::Share,
                    )
                    .await?;
                    commit_semantic_read(tx, deadline).await?;
                    Ok(composition)
                })
            })
            .await
    }
}

impl DurabilityRoot {
    /// Durable fresh-admission commit that revalidates every owner inside the
    /// commit transaction: the sealed composition is recomputed from the
    /// current S2 floors, #414 Character (under the recovery fence), #415
    /// assignment and guards, and the commit is rejected as stale authority
    /// unless it is exactly the composition the request was prepared from. Only
    /// the signing trust may be a newer observation that says the same.
    pub async fn commit_composed_fresh_admission(
        &self,
        character: &ReconciledCharacterAuthority<'_, '_>,
        holder: &NodeIncarnationProof,
        composition: &FreshAdmissionComposition,
        request: &FreshAdmissionCommitRequestV1,
        capabilities: CurrentCapabilityCheck,
    ) -> Result<FreshAdmissionDurableOutcomeV1> {
        self.commit_composed_fresh_admission_checked(
            character,
            holder,
            composition,
            request,
            capabilities.into(),
        )
        .await
    }

    /// Commit with a locked admission predicate that can return a specific refusal.
    pub async fn commit_composed_fresh_admission_checked(
        &self,
        character: &ReconciledCharacterAuthority<'_, '_>,
        holder: &NodeIncarnationProof,
        composition: &FreshAdmissionComposition,
        request: &FreshAdmissionCommitRequestV1,
        check: FreshAdmissionCheck,
    ) -> Result<FreshAdmissionDurableOutcomeV1> {
        let revalidate =
            self.fresh_admission_revalidation(character, holder, composition, request, check)?;
        FreshAdmissionStore::from_root(self.clone())
            .commit_revalidated(request, Some(revalidate))
            .await
    }

    /// Resolve an ambiguous fresh admission using the same owner checks as the commit.
    /// An exact receipt remains historical evidence even when the current owners changed.
    pub async fn reconcile_composed_fresh_admission(
        &self,
        character: &ReconciledCharacterAuthority<'_, '_>,
        holder: &NodeIncarnationProof,
        composition: &FreshAdmissionComposition,
        request: &FreshAdmissionCommitRequestV1,
        check: FreshAdmissionCheck,
    ) -> Result<FreshReconciliation> {
        let revalidate =
            self.fresh_admission_revalidation(character, holder, composition, request, check)?;
        FreshAdmissionStore::from_root(self.clone())
            .reconcile_revalidated(request.operation(), Some(revalidate))
            .await
    }

    fn fresh_admission_revalidation(
        &self,
        character: &ReconciledCharacterAuthority<'_, '_>,
        holder: &NodeIncarnationProof,
        composition: &FreshAdmissionComposition,
        request: &FreshAdmissionCommitRequestV1,
        check: FreshAdmissionCheck,
    ) -> Result<OwnerRevalidation<FreshAdmissionDecision>> {
        let recovery = character
            .record_for(self)
            .map_err(|_| DurabilityError::Unavailable)?;
        let holder = holder.clone();
        let expected = composition.clone();
        // The request must have been produced from exactly this composition,
        // so revalidating `expected.subject` revalidates the request's subject.
        let bound = expected.binds(request);
        let store = AdmissionGuardStore::from_root(self.clone());
        let capability_store = FreshAdmissionStore::from_root(self.clone());
        Ok(Box::new(move |tx| {
            Box::pin(async move {
                if !bound {
                    return Ok(FreshAdmissionDecision::StaleAuthority);
                }
                // The commit writes the presence and the holder into the first two guards.
                let subject = expected.subject.clone();
                match resolve_current(tx, &store, &recovery, &holder, subject, RowLock::Update)
                    .await
                {
                    Ok(current) => {
                        // ADMIT0: these are recomputed from locked Character, S2,
                        // assignment and runtime owners, never copied from `expected`.
                        let facts = &current.current.facts;
                        if !expected.still_holds(&current) {
                            return Ok(FreshAdmissionDecision::StaleAuthority);
                        }
                        let scope = RuntimeScopeRefV1::channel(facts.world_id, facts.channel_id);
                        let generation = facts.scope_ownership_generation;
                        let Some(policy) = capability_store
                            .current_runtime_policy(tx, scope, generation)
                            .await?
                        else {
                            return Ok(FreshAdmissionDecision::StaleAuthority);
                        };
                        if !super::platform_streams::admits_in_transaction(
                            tx,
                            false,
                            check.connection_source(),
                        )
                        .await?
                        {
                            return Ok(FreshAdmissionDecision::StaleAuthority);
                        }
                        Ok(check.decide(scope, generation, &policy))
                    }
                    Err(DurabilityError::Unavailable) => Ok(FreshAdmissionDecision::StaleAuthority),
                    Err(error) => Err(error),
                }
            })
        }))
    }
}

/// Resolve the sealed composition from the current owners inside `tx`. The
/// caller holds the admission relation locks. `guards` is the lock of the Account
/// and the Character guard.
async fn resolve_current(
    tx: &mut Transaction<'_, Postgres>,
    store: &AdmissionGuardStore,
    recovery: &CharacterRecoveryFenceV1,
    holder: &NodeIncarnationProof,
    subject: FreshAdmissionSubject,
    guards: RowLock,
) -> Result<FreshAdmissionComposition> {
    let rows = lock_subject(tx, store, recovery, holder, &subject, guards).await?;
    lock_fresh_trust(tx, TrustLock::Shared).await?;
    let sources = load_sources(tx, store, &subject, TrustLock::Shared).await?;
    resolve_locked(tx, holder, subject, rows, sources).await
}

async fn resolve_locked(
    tx: &mut Transaction<'_, Postgres>,
    holder: &NodeIncarnationProof,
    subject: FreshAdmissionSubject,
    rows: SubjectRows,
    sources: SubjectSources,
) -> Result<FreshAdmissionComposition> {
    let (world_id, channel_id) =
        channel_scope(subject.runtime_scope()).map_err(|_| DurabilityError::Unavailable)?;
    let high_water = writer_high_water(tx, false).await?;
    require_history_matches_high_water(tx, high_water).await?;
    let assignment = load_assignment(tx, &scope_key(world_id, channel_id), false)
        .await?
        .ok_or(DurabilityError::Unavailable)?;
    if assignment.state != AssignmentState::Assigned || assignment.holder != Some(holder.fact()) {
        return Err(DurabilityError::Unavailable);
    }
    let guards = [
        rows.account,
        rows.character,
        rows.runtime,
        sources.trust_guard,
    ]
    .into_iter()
    .collect::<Option<Vec<_>>>()
    .ok_or(DurabilityError::Unavailable)?;
    FreshAdmissionComposition::resolve(
        subject,
        guards,
        &sources.account,
        &sources.trust,
        &rows.record,
        assignment.ownership_generation,
    )
}

/// #414 owner/world binding: the Character belongs to exactly this Platform
/// AccountId (full 128-bit value) and the subject's World.
fn owned_by(record: &CharacterAuthorityRecord, subject: &FreshAdmissionSubject) -> bool {
    canonical_uuid(record.account_id.as_bytes()) == subject.account_id
        && record.world_id.as_bytes() == subject.world_id.as_bytes()
        && record.character_id.as_bytes() == subject.character_id.as_bytes()
}

fn canonical_uuid(value: &[u8; 16]) -> String {
    let hex: String = value.iter().map(|byte| format!("{byte:02x}")).collect();
    format!(
        "{}-{}-{}-{}-{}",
        &hex[0..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..32]
    )
}

/// The result of [`DurabilityRoot::compose_observed_fresh_admission`].
#[derive(Debug)]
pub enum ObservedFreshAdmission {
    Composed(Box<FreshAdmissionComposition>),
    /// `Stale` or `Conflict`: another publisher moved a guard first.
    NotPublished(GuardPublicationDisposition),
}

/// Sealed, already-resolved owner facts for one fresh admission. There is no
/// public constructor; only [`DurabilityRoot::compose_fresh_admission`] and
/// [`DurabilityRoot::compose_observed_fresh_admission`] create it from the locked owners.
#[derive(Debug, Clone, PartialEq)]
pub struct FreshAdmissionComposition {
    subject: FreshAdmissionSubject,
    rows: Vec<AdmissionAuthorityPublicationChangeV1>,
    security: FreshAccountSecurityObservationV1,
    signing: FreshSigningTrustObservationV1,
    current: FreshPublishedCurrentObservationV1,
}

impl FreshAdmissionComposition {
    /// Independently resolved observation for the authenticated pre-commit check.
    /// This snapshot is not commit authority: `commit_composed_fresh_admission`
    /// recomputes it under the deciding transaction's locks.
    pub fn runtime_capability_binding(&self) -> (RuntimeScopeRefV1, u64, &str) {
        let facts = &self.current.facts;
        (
            RuntimeScopeRefV1::channel(facts.world_id, facts.channel_id),
            facts.scope_ownership_generation,
            &facts.world_policy_revision,
        )
    }

    /// Whether `request`'s complete authority binding (subject, current
    /// facts, S2 observations and expected guards) was produced from this
    /// composition.
    fn binds(&self, request: &FreshAdmissionCommitRequestV1) -> bool {
        let binding = request.binding();
        binding.account_id == self.subject.account_id
            && binding.current_facts == self.current.facts
            && binding.signing == self.signing
            && binding.security == self.security
            && binding.expected_guards == self.rows
    }

    /// Whether the owners, read again as `current`, still say what this
    /// composition was made from. The guard rows decide on the signing trust;
    /// `resolve` already bound `signing` to its row.
    fn still_holds(&self, current: &Self) -> bool {
        current.subject == self.subject
            && current.security == self.security
            && current.current == self.current
            && current.rows.len() == self.rows.len()
            && current
                .rows
                .iter()
                .zip(&self.rows)
                .all(|(current, composed)| guard_row_still_holds(current, composed))
    }

    fn resolve(
        subject: FreshAdmissionSubject,
        rows: Vec<AdmissionAuthorityPublicationChangeV1>,
        account: &SourceFloor,
        trust: &SourceFloor,
        record: &CharacterAuthorityRecord,
        assignment_generation: u64,
    ) -> Result<Self> {
        let stale = DurabilityError::Unavailable;
        let [account_row, character_row, runtime_row, trust_row] = rows.as_slice() else {
            return Err(DurabilityError::InvalidStoredState);
        };
        // Account guard must carry exactly the current S2 account floor.
        let AdmissionAuthorityGuardStateV1::Account { security, presence } = &account_row.state
        else {
            return Err(DurabilityError::InvalidStoredState);
        };
        if *security
            != security_observation(
                &subject.account_id,
                account,
                account_row.publication_revision,
            )?
        {
            return Err(stale);
        }
        // SigningTrust guard must carry exactly the newest observation of its key.
        let (
            AdmissionAuthorityGuardStateV1::SigningTrust {
                public_key,
                trusted,
            },
            Facts::Trust {
                trusted: floor_trusted,
                public_key: floor_key,
            },
        ) = (&trust_row.state, trust.facts)
        else {
            return Err(DurabilityError::InvalidStoredState);
        };
        if trust_row.source.authority != trust.source_authority
            || trust_row.source.source_revision != trust.source_revision
            || trust_row.source.decision_identity != trust.decision_identity
            || trust_row.source.source_observed_at != trust.observed_at
            || trust_row.source.clock_uncertainty_seconds != trust.clock_uncertainty_seconds
            || *public_key != floor_key
            || *trusted != floor_trusted
        {
            return Err(stale);
        }
        // Character guard must match #414 ownership, world and lifecycle.
        let AdmissionAuthorityGuardStateV1::Character {
            account_id,
            world_id,
            eligible,
            lease_generation,
            holder,
        } = &character_row.state
        else {
            return Err(DurabilityError::InvalidStoredState);
        };
        if !owned_by(record, &subject)
            || *account_id != subject.account_id
            || *world_id != subject.world_id
            || !*eligible
        {
            return Err(stale);
        }
        // Runtime guard must be for the current #415 assignment generation.
        let AdmissionAuthorityGuardStateV1::Runtime {
            ownership_generation,
            ready,
            route_revision,
            runtime_observation_revision,
            ruleset_revision,
            content_revision,
            map_revision,
            world_policy_revision,
            offer_revision,
            ..
        } = &runtime_row.state
        else {
            return Err(DurabilityError::InvalidStoredState);
        };
        if *ownership_generation != assignment_generation {
            return Err(stale);
        }
        let proposed_lease_generation = lease_generation
            .checked_add(1)
            .ok_or(DurabilityError::InvalidStoredState)?;
        let signing = FreshSigningTrustObservationV1 {
            key_id: subject.signing_key_id.clone(),
            public_key: *public_key,
            trusted: *trusted,
            provenance: FreshEvidenceProvenanceV1 {
                source_authority: trust.source_authority.clone(),
                purpose: FreshEvidencePurposeV1::SigningTrust,
                scope: Fnd04EvidenceScope::FreshAdmission,
                source_revision: trust.source_revision,
                accepted_source_revision: trust.source_revision,
                decision_identity: trust.decision_identity.clone(),
                accepted_decision_identity: trust.decision_identity.clone(),
                source_observed_at: trust.observed_at,
                clock_uncertainty_seconds: trust.clock_uncertainty_seconds,
                publication_revision: trust_row.publication_revision,
            },
        };
        let current = FreshPublishedCurrentObservationV1 {
            facts: FreshCurrentEvidence {
                account_id: subject.account_id.clone(),
                character_id: subject.character_id,
                world_id: subject.world_id,
                channel_id: subject.channel_id,
                character_lease_generation: *lease_generation,
                route_revision: route_revision.clone(),
                runtime_observation_revision: runtime_observation_revision.clone(),
                scope_ownership_generation: *ownership_generation,
                ruleset_revision: ruleset_revision.clone(),
                content_revision: content_revision.clone(),
                map_revision: map_revision.clone(),
                world_policy_revision: world_policy_revision.clone(),
                offer_revision: offer_revision.clone(),
            },
            account_publication_revision: account_row.publication_revision,
            character_publication_revision: character_row.publication_revision,
            runtime_publication_revision: runtime_row.publication_revision,
            expected_lease_generation: *lease_generation,
            proposed_lease_generation,
            account_presence_available: presence.is_none(),
            character_eligible: *eligible && holder.is_none(),
            runtime_ready: *ready,
        };
        Ok(Self {
            security: security.clone(),
            rows: vec![
                account_row.clone(),
                character_row.clone(),
                runtime_row.clone(),
                trust_row.clone(),
            ],
            subject,
            signing,
            current,
        })
    }
}

impl fresh_source_sealed::Sealed for FreshAdmissionComposition {}

impl FreshDurabilityEvidenceSourceV1 for FreshAdmissionComposition {
    fn signing_trust(
        &self,
        key_id: &str,
        _now: i64,
    ) -> std::result::Result<FreshSigningTrustObservationV1, Fnd04EvidenceError> {
        if key_id != self.subject.signing_key_id {
            return Err(Fnd04EvidenceError::UnavailableOrStale);
        }
        Ok(self.signing.clone())
    }

    fn account_security(
        &self,
        account_id: &str,
        _now: i64,
    ) -> std::result::Result<FreshAccountSecurityObservationV1, Fnd04EvidenceError> {
        if account_id != self.subject.account_id {
            return Err(Fnd04EvidenceError::UnavailableOrStale);
        }
        Ok(self.security.clone())
    }
}

impl FreshDurabilityCurrentSourceV1 for FreshAdmissionComposition {
    fn current(
        &self,
        account_id: &str,
        character_id: CharacterId,
        _now: i64,
    ) -> std::result::Result<FreshPublishedCurrentObservationV1, Fnd04ConsumerError> {
        if account_id != self.subject.account_id || character_id != self.subject.character_id {
            return Err(Fnd04ConsumerError::FreshAccountCharacterConflict);
        }
        Ok(self.current.clone())
    }
}

impl AdmissionAuthorityPublicationCurrentSourceV1 for FreshAdmissionComposition {
    fn current_publications(
        &self,
        keys: &[AdmissionAuthorityGuardKeyV1],
    ) -> std::result::Result<
        Vec<Option<AdmissionAuthorityPublicationChangeV1>>,
        AdmissionAuthorityPublicationErrorV1,
    > {
        Ok(keys
            .iter()
            .map(|key| self.rows.iter().find(|row| &row.key == key).cloned())
            .collect())
    }
}

impl AdmissionClaimOwningSourceV1 for FreshAdmissionComposition {
    fn prepare_fresh_claim(
        &self,
        binding: &FreshAdmissionAuditBindingV1,
        now: i64,
    ) -> std::result::Result<AdmissionClaimTransitionEvidenceV1, AdmissionAuthorityPublicationErrorV1>
    {
        use AdmissionAuthorityPublicationErrorV1::Invalid;
        let predecessors = self.rows[..2].to_vec();
        let mut successors = predecessors.clone();
        for row in &mut successors {
            if row.source.authority != COMPOSITION_SOURCE_AUTHORITY {
                return Err(Invalid);
            }
            row.precondition = AdmissionPublicationPreconditionV1::CompareAndSet {
                expected_publication_revision: row.publication_revision,
            };
            row.publication_revision = row.publication_revision.checked_add(1).ok_or(Invalid)?;
            row.source.source_revision =
                row.source.source_revision.checked_add(1).ok_or(Invalid)?;
            row.source.decision_identity = format!("fresh-claim:{}", row.source.source_revision);
            row.source.source_observed_at = now;
            row.source.clock_uncertainty_seconds = 0;
            match &mut row.state {
                AdmissionAuthorityGuardStateV1::Account { security, presence } => {
                    security.provenance.publication_revision = row.publication_revision;
                    *presence = Some((self.subject.character_id, binding.candidate_session));
                }
                AdmissionAuthorityGuardStateV1::Character {
                    lease_generation,
                    holder,
                    ..
                } => {
                    *lease_generation = lease_generation.checked_add(1).ok_or(Invalid)?;
                    *holder = Some(binding.candidate_session);
                }
                _ => return Err(Invalid),
            }
        }
        Ok(AdmissionClaimTransitionEvidenceV1 {
            predecessors,
            successors,
            prepared_at: now,
        })
    }
}

#[cfg(test)]
mod renewed_trust_tests;
