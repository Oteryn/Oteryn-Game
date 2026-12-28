//! Canonical first-slice Character owner/world authority.
mod bootstrap_character;
mod creation_integrity;
pub mod creation_policy;

use super::db::{begin_semantic_transaction, commit_semantic_transaction};
use super::runtime_scope_assignment::{NodeIncarnationProof, prove_current_incarnation};
use super::{DurabilityError, DurabilityRoot};
use crate::admission_evidence::{Facts, Request, Response, decode_response};
use crate::character_bootstrap_intent::{
    BootstrapVersion, CharacterBootstrapIntentV1, CharacterInterpretationV1,
};
use crate::character_recovery_fence::{
    CharacterRecoveryFenceV1, CharacterRecoveryTransition, SealedCharacterRecoveryFence,
    recovery_record_digest,
};
use crate::domain::{AccountId, CharacterId, CharacterRevision, WorldId};
use crate::durability::db::commit_semantic_read;
use crate::foundation::{AuthenticatedTransportRefV1, GameSessionAuthoritySnapshot};
use crate::native_admission_source::restore_notice::{self, Report, RestoreNotice};
use oteryn_gameplay_characters::character_authority_audit::{
    EVENT_SCHEMA_REVISION, EVENT_TYPE_CHARACTER_AUTHORITY_BOOTSTRAPPED, RETENTION_PROFILE,
    encode_bootstrap,
};
use sqlx::Row;
use std::sync::LazyLock;

type Result<T> = std::result::Result<T, CharacterAuthorityError>;
const MAX_CONTEXT_BYTES: usize = 128;
const MAX_OPERATION_BINDING_BYTES: usize = 1024;
/// Current S1/S2 Platform account-security evidence consumed as an independent
/// bootstrap prerequisite: the fresh-admission account observation.
const ACCOUNT_SECURITY_OPERATION: &str = "ReadAccountSecurityV1";
const ACCOUNT_SECURITY_PURPOSE: &str = "platform_security";
const ACCOUNT_SECURITY_SCOPE: &str = "fresh_admission";
/// Existing FND-04 fresh security freshness window (seconds, less the source's
/// declared clock uncertainty); see `fnd04_verifier::fresh_source_deadline`.
const ACCOUNT_SECURITY_FRESH_SECONDS: i64 = 5;
const MAX_AUDIT_BATCH: u16 = 64;
/// The release id of this server build, recorded with every audit event so a
/// redelivery after an upgrade keeps the originating EventEnvelope value.
pub const SERVER_BUILD_ID: &str = oteryn_error_codes::SERVER_BUILD_ID;

#[derive(Debug)]
pub enum CharacterAuthorityError {
    Rejected,
    Conflict,
    /// The requested name's comparison key is already reserved (CHAR-NAME-1).
    NameUnavailable,
    Unavailable(DurabilityError),
}

impl From<DurabilityError> for CharacterAuthorityError {
    fn from(error: DurabilityError) -> Self {
        Self::Unavailable(error)
    }
}

/// Authority capability issued only after the sealed recovery fence matched the
/// database and the complete Character integrity check passed in this process.
pub struct ReconciledCharacterAuthority<'f, 's> {
    record: CharacterRecoveryFenceV1,
    root_identity: usize,
    root_liveness: std::sync::Weak<dyn std::any::Any + Send + Sync>,
    _seal: &'f SealedCharacterRecoveryFence<'s>,
}

impl ReconciledCharacterAuthority<'_, '_> {
    /// The capability is valid only on the exact root whose database was checked.
    pub fn record_for(&self, root: &DurabilityRoot) -> Result<CharacterRecoveryFenceV1> {
        if self.root_identity != root.root_identity() || self.root_liveness.strong_count() == 0 {
            return Err(CharacterAuthorityError::Rejected);
        }
        Ok(self.record.clone())
    }
}

pub(super) async fn current_gameplay_fence_in_transaction(
    store: &super::fresh_admission::FreshAdmissionStore,
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    session: crate::foundation::GameSessionId,
    reconnectable: bool,
) -> Result<Option<super::character_progression::CurrentCharacterGameplayFence>> {
    let current = store.current_session_in_transaction(tx, session).await;
    gameplay_fence_from_session_result(tx, session, reconnectable, current).await
}

async fn gameplay_fence_from_session_result(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    session: crate::foundation::GameSessionId,
    reconnectable: bool,
    current: std::result::Result<
        GameSessionAuthoritySnapshot<AuthenticatedTransportRefV1>,
        DurabilityError,
    >,
) -> Result<Option<super::character_progression::CurrentCharacterGameplayFence>> {
    let current = match current {
        Ok(current) => current,
        Err(DurabilityError::Unavailable) => {
            let exists: bool = sqlx::query_scalar(
                "SELECT EXISTS (SELECT 1 FROM game_durability_reconnect_sessions WHERE game_session_id=encode($1,'hex')::uuid)",
            )
            .bind(session.as_bytes().as_slice()).fetch_one(&mut **tx).await
            .map_err(DurabilityError::from)?;
            return if exists {
                Err(DurabilityError::Unavailable.into())
            } else {
                Ok(None)
            };
        }
        Err(error) => return Err(error.into()),
    };
    if current.session_state() == crate::foundation::GameSessionState::Terminal
        || (!reconnectable
            && current.session_state() != crate::foundation::GameSessionState::Active)
    {
        return Ok(None);
    }
    gameplay_fence_from_current_session(tx, &current)
        .await
        .map(Some)
}

async fn gameplay_fence_from_current_session(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    current: &GameSessionAuthoritySnapshot<AuthenticatedTransportRefV1>,
) -> Result<super::character_progression::CurrentCharacterGameplayFence> {
    let character = *current.commit().character_id().as_bytes();
    let character_id =
        CharacterId::from_bytes(character).map_err(|_| DurabilityError::InvalidStoredState)?;
    let Some(record) = read_current_character_in_transaction(tx, character).await? else {
        return Err(CharacterAuthorityError::Rejected);
    };
    Ok(
        super::character_progression::CurrentCharacterGameplayFence {
            character_id,
            // An activity replacement can retain the immutable source receipt.
            game_session_id: current.current_game_session_id(),
            connection_generation: current.current_connection_generation(),
            character_lease_generation: current.current_character_lease().generation(),
            runtime_scope: current.current_runtime_scope(),
            scope_ownership_generation: current.current_scope_generation(),
            expected_character_revision: record.revision,
        },
    )
}

fn uuid_v7_shape(value: &[u8; 16]) -> bool {
    value[6] >> 4 == 7 && value[8] & 0xc0 == 0x80
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CharacterAuthorityRecord {
    pub account_id: AccountId,
    pub character_id: CharacterId,
    pub world_id: WorldId,
    pub revision: CharacterRevision,
    pub event_id: [u8; 16],
    pub transaction_id: [u8; 16],
    /// Registered audit payload bytes. They are the deterministic encoding of
    /// the retained authority identities, pinned byte for byte for schema
    /// revision 1 by `registered_payload_bytes_are_pinned_for_schema_revision_one`.
    /// An exact retry therefore returns the same bytes even after ordinary
    /// expiry deleted the event, without retaining the payload past P90D.
    pub payload: Vec<u8>,
}

/// One committed audit event awaiting at-least-once publication.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CharacterAuditDelivery {
    pub event_id: [u8; 16],
    pub transaction_id: [u8; 16],
    pub occurred_at: i64,
    /// Originating server build for the EventEnvelope, captured at commit.
    pub server_build_id: String,
    pub payload: Vec<u8>,
}

fn bounded(value: &str) -> bool {
    !value.is_empty() && value.len() <= MAX_CONTEXT_BYTES
}

/// SRX-2 owner-approved exception for a registered historical starter token only.
/// Current tokens retain their existing control-owned interpretation proof; older
/// tokens require explicit registration for this World. Runtime cannot register them.
pub(super) async fn starter_revision_is_current_or_registered(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    world: &[u8],
    starter: &str,
    current: &str,
) -> std::result::Result<bool, DurabilityError> {
    if starter == current {
        return Ok(true);
    }
    Ok(sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM game_world_registered_starter_revisions WHERE world_id=encode($1,'hex')::uuid AND starter_template_revision=$2)")
        .bind(world).bind(starter).fetch_one(&mut **tx).await?)
}

/// Whether a stored receipt answers an operation of `version`. Version 5 and the retired
/// version 3 have the same binding layout, so only a receipt that holds 5 answers version 5.
/// `NULL` is a receipt from before migration 5239 or from an older binary.
fn committed_as(
    row: &sqlx::postgres::PgRow,
    version: BootstrapVersion,
) -> std::result::Result<bool, DurabilityError> {
    let stored: Option<i16> = row.try_get("intent_contract_version")?;
    let without = i16::from(BootstrapVersion::WithoutVocation.number());
    Ok((stored == Some(without)) == (version == BootstrapVersion::WithoutVocation))
}

impl DurabilityRoot {
    /// [`Self::reconcile_character_bootstrap_version`] for contract version 4.
    pub async fn reconcile_character_bootstrap(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        operation_id: [u8; 16],
    ) -> Result<Option<CharacterAuthorityRecord>> {
        self.reconcile_character_bootstrap_version(
            authority,
            operation_id,
            BootstrapVersion::WithVocation,
        )
        .await
    }

    /// Reconcile an uncertain bootstrap outcome by its operation identity and
    /// contract version, without re-authorizing: the committed result, or `None`
    /// if nothing committed. An expired intent can therefore still be reconciled.
    /// An operation committed in the other version is a conflict.
    pub async fn reconcile_character_bootstrap_version(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        operation_id: [u8; 16],
        version: BootstrapVersion,
    ) -> Result<Option<CharacterAuthorityRecord>> {
        if !uuid_v7_shape(&operation_id) {
            return Err(CharacterAuthorityError::Rejected);
        }
        let recovery = authority.record_for(self)?;
        self.try_issue_semantic_pass()?.run(move |holder, deadline| Box::pin(async move {
            let mut tx = begin_semantic_transaction(holder, deadline).await?;
            assert_recovery_fence(&mut tx, &recovery).await?;
            let row = sqlx::query("SELECT o.account_id::text, o.world_id::text, o.character_id::text, o.event_id::text, o.transaction_id::text, o.intent_contract_version FROM game_character_operation_receipts o WHERE o.operation_id = encode($1, 'hex')::uuid")
                .bind(operation_id.as_slice()).fetch_optional(&mut *tx).await?;
            let record = match row {
                Some(row) if !committed_as(&row, version)? => {
                    return Ok(Err(CharacterAuthorityError::Conflict));
                }
                Some(row) => Some(read_record_row(&row, uuid_text(row.try_get("account_id")?)?, uuid_text(row.try_get("world_id")?)?)?),
                None => None,
            };
            commit_semantic_read(tx, deadline).await?;
            Ok(Ok(record))
        })).await?
    }

    pub async fn read_current_character(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        character_id: CharacterId,
    ) -> Result<CharacterAuthorityRecord> {
        use super::CheckoutOutcome;
        loop {
            match self
                .checkout_current_character(authority, character_id)
                .await
                .checkout_outcome()
            {
                CheckoutOutcome::Acquired(record) => return Ok(record),
                CheckoutOutcome::Busy(busy) => {
                    if !self.wait_step_turn(std::panic::Location::caller()).await {
                        return Err(DurabilityError::HolderBusy(busy).into());
                    }
                }
                CheckoutOutcome::Failed(error) => return Err(error),
            }
        }
    }

    /// The current Character row without a lock, for a caller that only compares it.
    pub async fn observe_current_character(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        character_id: CharacterId,
    ) -> Result<CharacterAuthorityRecord> {
        let recovery = authority.record_for(self)?;
        let character = *character_id.as_bytes();
        self.run_pooled_read(&mut (), move |connection, deadline, ()| {
            Box::pin(async move {
                let mut tx = super::db::begin_observation_transaction(connection, deadline).await?;
                observe_recovery_fence(&mut tx, &recovery).await?;
                let record = read_current_character_in_transaction(&mut tx, character).await?;
                commit_semantic_read(tx, deadline).await?;
                Ok(record)
            })
        })
        .await?
        .ok_or(CharacterAuthorityError::Rejected)
    }

    pub(super) async fn checkout_current_character(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        character_id: CharacterId,
    ) -> super::CheckoutResult<CharacterAuthorityRecord, CharacterAuthorityError> {
        use super::{CheckoutOutcome, CheckoutResult};
        let recovery = match authority.record_for(self) {
            Ok(recovery) => recovery,
            Err(error) => return CheckoutResult::from_outcome(CheckoutOutcome::Failed(error)),
        };
        let pass = match self.checkout_semantic_pass().checkout_outcome() {
            CheckoutOutcome::Acquired(pass) => pass,
            CheckoutOutcome::Busy(busy) => {
                return CheckoutResult::from_outcome(CheckoutOutcome::Busy(busy));
            }
            CheckoutOutcome::Failed(error) => {
                return CheckoutResult::from_outcome(CheckoutOutcome::Failed(error.into()));
            }
        };
        CheckoutResult::from_outcome(
            match self.read_character_pass(pass, recovery, character_id).await {
                Ok(record) => CheckoutOutcome::Acquired(record),
                Err(error) => CheckoutOutcome::Failed(error),
            },
        )
    }

    /// Admission's first Character read waits for the holder to be returned or recovered.
    /// Acquire the actual pass so another owner cannot take it between readiness and the read.
    pub async fn read_current_character_when_ready(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        character_id: CharacterId,
    ) -> Result<CharacterAuthorityRecord> {
        let recovery = authority.record_for(self)?;
        let pass = self.issue_ready_semantic_pass().await?;
        self.read_character_pass(pass, recovery, character_id).await
    }

    async fn read_character_pass(
        &self,
        pass: super::db::IssuedSemanticPass,
        recovery: CharacterRecoveryFenceV1,
        character_id: CharacterId,
    ) -> Result<CharacterAuthorityRecord> {
        let character = *character_id.as_bytes();
        // Yield the shared holder promptly if the fenced read hits a PostgreSQL lock.
        self.with_periodic_lock_budget(pass.run(move |holder, deadline| {
            Box::pin(async move {
                let mut tx = begin_semantic_transaction(holder, deadline).await?;
                assert_recovery_fence(&mut tx, &recovery).await?;
                let Some(record) =
                    read_current_character_in_transaction(&mut tx, character).await?
                else {
                    return Ok(Err(CharacterAuthorityError::Rejected));
                };
                commit_semantic_read(tx, deadline).await?;
                Ok(Ok(record))
            })
        }))
        .await
        .map_err(CharacterAuthorityError::from)
        .and_then(|result| result)
    }

    /// Read a live session and its current Character revision in one fenced pass.
    /// Periodic gameplay consumers need both, so they must not return and reacquire
    /// the single holder between the admission journal and Character reads.
    #[track_caller]
    pub fn read_current_gameplay_fence(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        session: crate::foundation::GameSessionId,
    ) -> impl Future<
        Output = Result<Option<super::character_progression::CurrentCharacterGameplayFence>>,
    > + Send {
        self.read_gameplay_fence(
            authority,
            session,
            false,
            true,
            std::panic::Location::caller(),
        )
    }

    /// The gameplay fence of an active session: on a read connection when the root has them, so
    /// that a login need not queue behind the writers of the Channel.
    pub async fn read_active_gameplay_fence(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        session: crate::foundation::GameSessionId,
    ) -> Result<Option<super::character_progression::CurrentCharacterGameplayFence>> {
        if self.has_read_connections() {
            return self
                .observe_current_gameplay_fence(authority, session, false)
                .await;
        }
        self.read_gameplay_fence_matching(authority, session, |current| {
            current.session_state() == crate::foundation::GameSessionState::Active
        })
        .await
    }

    /// Check the operation's exact session binding and read its Character fence
    /// in one holder pass. Only a current row can disprove the binding.
    pub async fn read_gameplay_fence_matching(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        session: crate::foundation::GameSessionId,
        matches: impl FnOnce(&GameSessionAuthoritySnapshot<AuthenticatedTransportRefV1>) -> bool
        + Send
        + 'static,
    ) -> Result<Option<super::character_progression::CurrentCharacterGameplayFence>> {
        let recovery = authority.record_for(self)?;
        let store = super::fresh_admission::FreshAdmissionStore::from_root(self.clone());
        self.issue_step_pass()
            .await?
            .run_read_as_task(move |holder, deadline| {
                Box::pin(async move {
                    let mut tx = begin_semantic_transaction(holder, deadline).await?;
                    assert_recovery_fence(&mut tx, &recovery).await?;
                    super::db::lock_admission_relations(&mut tx).await?;
                    let current = store
                        .current_session_in_transaction(&mut tx, session)
                        .await?;
                    let fence = if matches(&current) {
                        gameplay_fence_from_current_session(&mut tx, &current)
                            .await
                            .map(Some)
                    } else {
                        Ok(None)
                    };
                    if fence.is_ok() {
                        commit_semantic_read(tx, deadline).await?;
                    }
                    Ok(fence)
                })
            })
            .await?
    }

    /// Current session and Character revision for advisory projections.
    #[track_caller]
    pub fn observe_current_gameplay_fence(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        session: crate::foundation::GameSessionId,
        reconnectable: bool,
    ) -> impl Future<
        Output = Result<Option<super::character_progression::CurrentCharacterGameplayFence>>,
    > + Send {
        self.read_gameplay_fence(
            authority,
            session,
            true,
            reconnectable,
            std::panic::Location::caller(),
        )
    }

    async fn read_gameplay_fence(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        session: crate::foundation::GameSessionId,
        observation: bool,
        reconnectable: bool,
        caller: &'static std::panic::Location<'static>,
    ) -> Result<Option<super::character_progression::CurrentCharacterGameplayFence>> {
        let recovery = authority.record_for(self)?;
        let store = super::fresh_admission::FreshAdmissionStore::from_root(self.clone());
        if observation && self.has_read_connections() {
            return self
                .run_pooled_read(&mut (), move |connection, deadline, ()| {
                    Box::pin(async move {
                        let mut tx =
                            super::db::begin_observation_transaction(connection, deadline).await?;
                        observe_recovery_fence(&mut tx, &recovery).await?;
                        let fence = current_gameplay_fence_in_transaction(
                            &store,
                            &mut tx,
                            session,
                            reconnectable,
                        )
                        .await;
                        if let Err(CharacterAuthorityError::Unavailable(error)) = fence {
                            return Err(error);
                        }
                        commit_semantic_read(tx, deadline).await?;
                        Ok(fence)
                    })
                })
                .await?;
        }
        let tag = super::db::holder_metrics::Tag::CharacterFence {
            operation: if observation {
                "observe_current_gameplay_fence"
            } else {
                "read_current_gameplay_fence"
            },
            caller,
        };
        let read =
            self.issue_tagged_step_pass(tag)
                .await?
                .run_read_as_task(move |holder, deadline| {
                    Box::pin(async move {
                        let mut tx = if observation {
                            let mut tx =
                                super::db::begin_observation_transaction(holder, deadline).await?;
                            observe_recovery_fence(&mut tx, &recovery).await?;
                            tx
                        } else {
                            let mut tx = begin_semantic_transaction(holder, deadline).await?;
                            assert_recovery_fence(&mut tx, &recovery).await?;
                            super::db::lock_admission_relations(&mut tx).await?;
                            tx
                        };
                        let fence = if observation {
                            current_gameplay_fence_in_transaction(
                                &store,
                                &mut tx,
                                session,
                                reconnectable,
                            )
                            .await
                        } else {
                            // Only the explicit admission relation fence above authorizes
                            // reusing the reconnect row from the origin receipt statement.
                            let current = store
                                .current_session_with_locked_origin_state(&mut tx, session)
                                .await;
                            gameplay_fence_from_session_result(
                                &mut tx,
                                session,
                                reconnectable,
                                current,
                            )
                            .await
                        };
                        if let Err(CharacterAuthorityError::Unavailable(error)) = fence {
                            return Err(error);
                        }
                        if fence.is_ok() {
                            commit_semantic_read(tx, deadline).await?;
                        }
                        Ok(fence)
                    })
                });
        self.with_periodic_lock_budget(read).await?
    }

    /// Current sex, read beneath the reconciled Character authority.
    pub async fn read_character_sex(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        character_id: CharacterId,
    ) -> std::result::Result<crate::domain::appearance::Sex, DurabilityError> {
        let character = *character_id.as_bytes();
        let recovery = authority
            .record_for(self)
            .map_err(|_| DurabilityError::Unavailable)?;
        self.issue_semantic_pass_in_turn().await?.run(move |holder, deadline| Box::pin(async move {
            let mut tx = begin_semantic_transaction(holder, deadline).await?;
            assert_recovery_fence(&mut tx, &recovery).await?;
            let sex: Option<i16> = sqlx::query_scalar("SELECT sex FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid AND lifecycle=1")
                .bind(character.as_slice()).fetch_optional(&mut *tx).await?.flatten();
            let sex = match sex {
                Some(1) => crate::domain::appearance::Sex::Female,
                Some(2) => crate::domain::appearance::Sex::Male,
                _ => return Err(DurabilityError::InvalidStoredState),
            };
            commit_semantic_read(tx, deadline).await?;
            Ok(sex)
        })).await
    }

    /// Root-owned interpretation under the recovered authority. Profile, ruleset and
    /// content remain current. Only an explicitly World-registered historical starter
    /// revision may differ (owner-approved SRX-2); the root's tuple is never rewritten.
    /// `Ok(None)` refuses an unregistered starter or any other context mismatch.
    pub async fn read_character_root_interpretation(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        character_id: CharacterId,
    ) -> Result<Option<CharacterInterpretationV1>> {
        let character = *character_id.as_bytes();
        let recovery = authority.record_for(self)?;
        self.try_issue_semantic_pass()?
            .run(move |holder, deadline| {
                Box::pin(async move {
                    let mut tx = begin_semantic_transaction(holder, deadline).await?;
                    assert_recovery_fence(&mut tx, &recovery).await?;
                    let Some(interpretation) =
                        read_root_interpretation_in_transaction(&mut tx, character).await?
                    else {
                        return Ok(Err(CharacterAuthorityError::Rejected));
                    };
                    commit_semantic_read(tx, deadline).await?;
                    Ok(Ok(interpretation))
                })
            })
            .await?
    }

    /// Issue the authority capability for a sealed recovery fence: the database's
    /// latest admission must equal the fence and the full integrity check must pass.
    pub async fn open_character_authority<'f, 's>(
        &self,
        seal: &'f SealedCharacterRecoveryFence<'s>,
    ) -> Result<ReconciledCharacterAuthority<'f, 's>> {
        self.open_character_authority_with_proficiency_definitions(seal, None)
            .await
    }
    /// Same sealed recovery authority; the optional source resolves historical maps only.
    pub async fn open_character_authority_with_proficiency_definitions<'f, 's>(
        &self,
        seal: &'f SealedCharacterRecoveryFence<'s>,
        definitions: Option<
            std::sync::Arc<dyn super::character_proficiency::ProficiencyDefinitions>,
        >,
    ) -> Result<ReconciledCharacterAuthority<'f, 's>> {
        let record = seal.record().clone();
        let checked = record.clone();
        self.try_issue_semantic_pass()?
            .run(move |holder, deadline| {
                Box::pin(async move {
                    let mut tx = begin_semantic_transaction(holder, deadline).await?;
                    observe_character_authority_check(
                        CharacterAuthorityCheck::RecoveryFence,
                        assert_recovery_fence(&mut tx, &checked).await,
                    )?;
                    if restore_notice_pending(&mut tx, checked.recovery_generation).await? {
                        return Err(DurabilityError::Unavailable);
                    }
                    verify_character_integrity(&mut tx, definitions.as_deref()).await?;
                    commit_semantic_read(tx, deadline).await?;
                    Ok(Ok::<(), CharacterAuthorityError>(()))
                })
            })
            .await??;
        Ok(ReconciledCharacterAuthority {
            record,
            root_identity: self.root_identity(),
            root_liveness: self.root_liveness(),
            _seal: seal,
        })
    }

    /// Admit a fresh store only after Operations has explicitly created generation one.
    pub async fn admit_fresh_character_recovery(
        &self,
        recovery: &CharacterRecoveryTransition<'_>,
    ) -> Result<()> {
        if recovery.record().recovery_generation != 1
            || recovery.record().predecessor_generation != 0
        {
            return Err(CharacterAuthorityError::Rejected);
        }
        let record = recovery.record().clone();
        self.try_issue_semantic_pass()?.run(move |holder, deadline| Box::pin(async move {
            let mut tx = begin_semantic_transaction(holder, deadline).await?;
            // The definer admits generation one only into an empty Character
            // store; any surviving Character row is evidence of prior state,
            // except exactly this admission re-run after a lost acknowledgement
            // (migration 0007).
            let admitted: bool = sqlx::query_scalar("SELECT game_character_admit_fresh_recovery($1, encode($2,'hex')::uuid, $3::numeric, $4)")
                .bind(&record.authority_scope_id)
                .bind(record.recovery_event_id.as_slice())
                .bind(record.issued_at.to_string())
                .bind(&record.issuer_identity)
                .fetch_one(&mut *tx).await?;
            if !admitted {
                return Ok(Err(CharacterAuthorityError::Conflict));
            }
            commit_semantic_transaction(tx, deadline).await?;
            Ok(Ok(()))
        })).await?
    }

    /// Control-plane: configure the current Character interpretation. It is
    /// refused until the fresh generation-one recovery store is admitted,
    /// because that admission requires empty Character tables (OPS-NODE-BOOT-01
    /// D2). Returns the current interpretation revision.
    pub async fn configure_character_interpretation(
        &self,
        profile: &str,
        ruleset: &str,
        content: &str,
        starter: &str,
    ) -> Result<i64> {
        let values = [profile, ruleset, content, starter].map(str::to_owned);
        self.try_issue_semantic_pass()?
            .run(move |holder, deadline| {
                Box::pin(async move {
                    let mut tx = begin_semantic_transaction(holder, deadline).await?;
                    let admitted: bool = sqlx::query_scalar(
                        "SELECT EXISTS (SELECT 1 FROM game_character_recovery_admissions)",
                    )
                    .fetch_one(&mut *tx)
                    .await?;
                    if !admitted {
                        return Ok(Err(CharacterAuthorityError::Rejected));
                    }
                    let revision: i64 = sqlx::query_scalar(
                        "SELECT game_character_configure_interpretation($1, $2, $3, $4)",
                    )
                    .bind(&values[0])
                    .bind(&values[1])
                    .bind(&values[2])
                    .bind(&values[3])
                    .fetch_one(&mut *tx)
                    .await?;
                    commit_semantic_transaction(tx, deadline).await?;
                    Ok(Ok(revision))
                })
            })
            .await?
    }

    /// The active (highest-revision) Character interpretation, or `None` before the first one.
    /// Read-only; saved characters are bound to these tokens.
    pub async fn active_character_interpretation(
        &self,
    ) -> Result<Option<(i64, CharacterInterpretationV1)>> {
        self.try_issue_semantic_pass()?
            .run(move |holder, deadline| {
                Box::pin(async move {
                    let mut tx = begin_semantic_transaction(holder, deadline).await?;
                    let active = current_interpretation(&mut tx).await?;
                    commit_semantic_read(tx, deadline).await?;
                    Ok(Ok(active))
                })
            })
            .await?
    }

    /// Admit the successor and retain the exact Platform notice atomically.
    /// Serving remains fenced until Platform records that notice, including after a crash.
    pub async fn reconcile_character_restore(
        &self,
        transition: CharacterRecoveryTransition<'_>,
        notice: &RestoreNotice,
        publish: impl Future<Output = Report>,
    ) -> Result<Report> {
        let record = transition.record();
        if notice.restore_event_id != record.recovery_event_id
            || notice.restored_generation != record.predecessor_generation
            || notice.new_recovery_generation != record.recovery_generation
        {
            return Err(CharacterAuthorityError::Conflict);
        }
        let body = restore_notice::encode(notice).map_err(|_| CharacterAuthorityError::Rejected)?;
        self.reconcile_character_recovery_with_notice(&transition, None, Some(body.clone()))
            .await?;
        let report = publish.await;
        if report.result.is_ok() {
            let generation = record.recovery_generation.to_string();
            self.try_issue_semantic_pass()?
                .run(move |holder, deadline| {
                    Box::pin(async move {
                        let mut tx = begin_semantic_transaction(holder, deadline).await?;
                        let updated = sqlx::query(
                            "UPDATE game_character_restore_notices SET platform_recorded=true
                     WHERE recovery_generation=$1::numeric AND notice=$2",
                        )
                        .bind(generation)
                        .bind(body)
                        .execute(&mut *tx)
                        .await?;
                        if updated.rows_affected() != 1 {
                            return Err(DurabilityError::Unavailable);
                        }
                        commit_semantic_transaction(tx, deadline).await
                    })
                })
                .await?;
        }
        drop(transition);
        Ok(report)
    }

    /// Reconcile a strict external successor while the exclusive generation guard is held.
    pub async fn reconcile_character_recovery(
        &self,
        recovery: &CharacterRecoveryTransition<'_>,
    ) -> Result<()> {
        self.reconcile_character_recovery_with_proficiency_definitions(recovery, None)
            .await
    }
    /// Same exclusive successor proof and admission transaction, with retained map verification.
    pub async fn reconcile_character_recovery_with_proficiency_definitions(
        &self,
        recovery: &CharacterRecoveryTransition<'_>,
        definitions: Option<
            std::sync::Arc<dyn super::character_proficiency::ProficiencyDefinitions>,
        >,
    ) -> Result<()> {
        self.reconcile_character_recovery_with_notice(recovery, definitions, None)
            .await
    }

    async fn reconcile_character_recovery_with_notice(
        &self,
        recovery: &CharacterRecoveryTransition<'_>,
        definitions: Option<
            std::sync::Arc<dyn super::character_proficiency::ProficiencyDefinitions>,
        >,
        notice: Option<String>,
    ) -> Result<()> {
        let record = recovery.record().clone();
        self.try_issue_semantic_pass()?.run(move |holder, deadline| Box::pin(async move {
            let mut tx = begin_semantic_transaction(holder, deadline).await?;
            // Serialize successor admission against all command fence checks. Acquire
            // this gate in a separate statement so the following READ COMMITTED
            // snapshot includes any predecessor transaction that just completed.
            sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended('oteryn:character-recovery-admission', 0))")
                .execute(&mut *tx).await?;
            // The control role may lock this row only through the definer.
            let current: Option<String> = sqlx::query_scalar("SELECT recovery_generation::text FROM game_admin_lock_character_recovery_admission()")
                .fetch_optional(&mut *tx).await?;
            let current = current.ok_or(DurabilityError::Unavailable)?.parse::<u64>().map_err(|_| DurabilityError::Unavailable)?;
            if current == record.recovery_generation {
                assert_recovery_fence(&mut tx, &record).await?;
            } else if current == record.predecessor_generation {
                if restore_notice_pending(&mut tx, current).await? {
                    return Ok(Err(CharacterAuthorityError::Conflict));
                }
                assert_predecessor_admission(&mut tx, &record).await?;
                insert_recovery_admission(&mut tx, &record, notice.as_deref()).await?;
            } else {
                return Ok(Err(CharacterAuthorityError::Conflict));
            }
            if let Some(notice) = notice {
                sqlx::query("INSERT INTO game_character_restore_notices(recovery_generation,notice)
                             VALUES($1::numeric,$2) ON CONFLICT DO NOTHING")
                    .bind(record.recovery_generation.to_string()).bind(&notice).execute(&mut *tx).await?;
                let retained: String = sqlx::query_scalar(
                    "SELECT notice FROM game_character_restore_notices WHERE recovery_generation=$1::numeric",
                ).bind(record.recovery_generation.to_string()).fetch_one(&mut *tx).await?;
                if retained != notice {
                    return Ok(Err(CharacterAuthorityError::Conflict));
                }
            }
            // This is the explicit reconciliation point. Domain-specific integrity checks grow
            // here; restored receipts/audit/outbox never replace the external predecessor proof.
            verify_character_integrity(&mut tx, definitions.as_deref()).await?;
            commit_semantic_transaction(tx, deadline).await?;
            Ok(Ok(()))
        })).await?
    }

    /// Committed audit events not yet acknowledged, oldest first. Publication is
    /// at-least-once: an event stays pending until its exact acknowledgement.
    pub async fn pending_character_audit(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        limit: u16,
    ) -> Result<Vec<CharacterAuditDelivery>> {
        if limit == 0 || limit > MAX_AUDIT_BATCH {
            return Err(CharacterAuthorityError::Rejected);
        }
        let recovery = authority.record_for(self)?;
        self.try_issue_semantic_pass()?.run(move |holder, deadline| Box::pin(async move {
            let mut tx = begin_semantic_transaction(holder, deadline).await?;
            assert_recovery_fence(&mut tx, &recovery).await?;
            let rows = sqlx::query("SELECT event_id::text, transaction_id::text, occurred_at, server_build_id, payload FROM game_character_audit_outbox WHERE publication_state = 1 ORDER BY occurred_at, game_character_audit_outbox.event_id LIMIT $1")
                .bind(i64::from(limit)).fetch_all(&mut *tx).await?;
            let mut deliveries = Vec::with_capacity(rows.len());
            for row in &rows {
                deliveries.push(CharacterAuditDelivery {
                    event_id: uuid_text(row.try_get("event_id")?)?,
                    transaction_id: uuid_text(row.try_get("transaction_id")?)?,
                    occurred_at: row.try_get("occurred_at")?,
                    server_build_id: row.try_get("server_build_id")?,
                    payload: row.try_get("payload")?,
                });
            }
            commit_semantic_read(tx, deadline).await?;
            Ok(Ok(deliveries))
        })).await?
    }

    /// Record the exact published event. Replaying an acknowledgement is a no-op.
    pub async fn acknowledge_character_audit(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        event_id: [u8; 16],
    ) -> Result<()> {
        let recovery = authority.record_for(self)?;
        self.try_issue_semantic_pass()?.run(move |holder, deadline| Box::pin(async move {
            let mut tx = begin_semantic_transaction(holder, deadline).await?;
            assert_recovery_fence(&mut tx, &recovery).await?;
            let state: Option<i16> = sqlx::query_scalar("SELECT publication_state FROM game_character_audit_outbox WHERE event_id = encode($1,'hex')::uuid FOR UPDATE")
                .bind(event_id.as_slice()).fetch_optional(&mut *tx).await?;
            match state {
                None => return Ok(Err(CharacterAuthorityError::Rejected)),
                Some(1) => {
                    sqlx::query("UPDATE game_character_audit_outbox SET publication_state = 2, published_at = greatest(occurred_at, floor(extract(epoch FROM statement_timestamp())*1000)::bigint) WHERE event_id = encode($1,'hex')::uuid")
                        .bind(event_id.as_slice()).execute(&mut *tx).await?;
                }
                Some(_) => {}
            }
            commit_semantic_transaction(tx, deadline).await?;
            Ok(Ok(()))
        })).await?
    }

    /// Ordinary expiry: delete unheld events (envelope and payload) past the
    /// registered P90D ceiling. No pseudonymous copy is retained.
    pub async fn expire_character_audit(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        batch: u16,
    ) -> Result<u64> {
        if batch == 0 || batch > MAX_AUDIT_BATCH {
            return Err(CharacterAuthorityError::Rejected);
        }
        let recovery = authority.record_for(self)?;
        self.try_issue_semantic_pass()?
            .run(move |holder, deadline| {
                Box::pin(async move {
                    let mut tx = begin_semantic_transaction(holder, deadline).await?;
                    assert_recovery_fence(&mut tx, &recovery).await?;
                    // The definer boundary serializes with holds on the retention lock
                    // and deletes only unheld records past expiry (migration 0006).
                    let deleted: i64 = sqlx::query_scalar("SELECT game_character_expire_audit($1)")
                        .bind(i32::from(batch))
                        .fetch_one(&mut *tx)
                        .await?;
                    commit_semantic_transaction(tx, deadline).await?;
                    Ok(Ok(
                        u64::try_from(deleted).map_err(|_| DurabilityError::InvalidStoredState)?
                    ))
                })
            })
            .await?
    }
}

/// A restore goes through the definer (migration 5222): it checks the predecessor
/// again and writes the admission and its notice together. Without a notice this
/// is the owner's direct write; no granted role holds that INSERT.
async fn insert_recovery_admission(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    record: &CharacterRecoveryFenceV1,
    notice: Option<&str>,
) -> std::result::Result<(), DurabilityError> {
    let predecessor_digest = predecessor_evidence(record);
    let Some(notice) = notice else {
        sqlx::query("INSERT INTO game_character_recovery_admissions(authority_scope_id, recovery_generation, recovery_event_id, predecessor_generation, predecessor_digest, issued_at, issuer_identity, reconciled_at) VALUES ($1, $2::numeric, encode($3,'hex')::uuid, $4::numeric, $7, $5::numeric, $6, floor(extract(epoch FROM statement_timestamp())*1000)::bigint)")
            .bind(&record.authority_scope_id)
            .bind(record.recovery_generation.to_string())
            .bind(record.recovery_event_id.as_slice())
            .bind(record.predecessor_generation.to_string())
            .bind(record.issued_at.to_string())
            .bind(&record.issuer_identity)
            .bind(predecessor_digest)
            .execute(&mut **tx).await?;
        return Ok(());
    };
    let admitted: bool = sqlx::query_scalar("SELECT game_character_admit_successor_recovery($1, encode($2,'hex')::uuid, $3::numeric, $4, $5::numeric, $6, $7)")
        .bind(&record.authority_scope_id)
        .bind(record.recovery_event_id.as_slice())
        .bind(record.predecessor_generation.to_string())
        .bind(predecessor_digest)
        .bind(record.issued_at.to_string())
        .bind(&record.issuer_identity)
        .bind(notice)
        .fetch_one(&mut **tx).await?;
    if admitted {
        Ok(())
    } else {
        Err(DurabilityError::Unavailable)
    }
}

/// Match the local seal to the current admission and hold it through an offline write.
pub async fn lock_character_recovery_seal(
    tx: &mut sqlx::PgTransaction<'_>,
    seal: &SealedCharacterRecoveryFence<'_>,
) -> std::result::Result<(), DurabilityError> {
    assert_recovery_fence(tx, seal.record()).await
}

async fn restore_notice_pending(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    generation: u64,
) -> std::result::Result<bool, DurabilityError> {
    Ok(sqlx::query_scalar(
        "SELECT EXISTS (SELECT FROM game_character_restore_notices
                        WHERE recovery_generation=$1::numeric AND NOT platform_recorded)",
    )
    .bind(generation.to_string())
    .fetch_one(&mut **tx)
    .await?)
}

/// Compare the latest admission with `record`, holding it FOR SHARE.
pub(super) async fn assert_recovery_fence(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    record: &CharacterRecoveryFenceV1,
) -> std::result::Result<(), DurabilityError> {
    if recovery_fence_is_current(tx, record, true).await? {
        Ok(())
    } else {
        Err(DurabilityError::Unavailable)
    }
}

/// Snapshot comparison for advisory reads only; this never authorizes a mutation.
pub(super) async fn observe_recovery_fence(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    record: &CharacterRecoveryFenceV1,
) -> std::result::Result<(), DurabilityError> {
    if recovery_fence_is_current(tx, record, false).await? {
        Ok(())
    } else {
        Err(DurabilityError::Unavailable)
    }
}

/// A verified successor is a permanent fence for the caller's captured admission.
/// Callers may distinguish it from failed reads without relaxing the write fence.
pub(super) async fn recovery_fence_is_current(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    record: &CharacterRecoveryFenceV1,
    lock: bool,
) -> std::result::Result<bool, DurabilityError> {
    // A row lock alone cannot fence an append-only successor: a SELECT queued
    // behind reconciliation can retain a snapshot containing only its predecessor.
    // The shared transaction gate precedes the SELECT and stays held through commit.
    if lock {
        sqlx::query("SELECT pg_advisory_xact_lock_shared(hashtextextended('oteryn:character-recovery-admission', 0))")
            .execute(&mut **tx)
            .await?;
    }
    let sql = if lock {
        "SELECT authority_scope_id, recovery_generation::text, recovery_event_id::text, predecessor_generation::text, predecessor_digest, issued_at::text, issuer_identity FROM game_admin_lock_character_recovery_admission()"
    } else {
        "SELECT authority_scope_id, recovery_generation::text, recovery_event_id::text, predecessor_generation::text, predecessor_digest, issued_at::text, issuer_identity FROM game_character_recovery_admissions a ORDER BY a.recovery_generation DESC LIMIT 1"
    };
    let row = sqlx::query(sql)
        .fetch_optional(&mut **tx)
        .await?
        .ok_or(DurabilityError::Unavailable)?;
    compare_recovery_fence(&row, record)
}

pub(super) fn compare_recovery_fence(
    row: &sqlx::postgres::PgRow,
    record: &CharacterRecoveryFenceV1,
) -> std::result::Result<bool, DurabilityError> {
    let generation = row
        .try_get::<String, _>("recovery_generation")?
        .parse::<u64>()
        .map_err(|_| DurabilityError::Unavailable)?;
    let scope = row.try_get::<String, _>("authority_scope_id")?;
    if scope == record.authority_scope_id && generation > record.recovery_generation {
        return Ok(false);
    }
    let predecessor = row
        .try_get::<String, _>("predecessor_generation")?
        .parse::<u64>()
        .map_err(|_| DurabilityError::Unavailable)?;
    let issued_at = row
        .try_get::<String, _>("issued_at")?
        .parse::<u64>()
        .map_err(|_| DurabilityError::Unavailable)?;
    if scope != record.authority_scope_id
        || generation != record.recovery_generation
        || uuid_text(row.try_get("recovery_event_id")?)? != record.recovery_event_id
        || predecessor != record.predecessor_generation
        || issued_at != record.issued_at
        || row.try_get::<String, _>("issuer_identity")? != record.issuer_identity
        || stored_predecessor_evidence(row)? != predecessor_evidence(record)
    {
        return Err(DurabilityError::Unavailable);
    }
    Ok(true)
}

/// Predecessor evidence as stored: absent for generation one.
fn predecessor_evidence(record: &CharacterRecoveryFenceV1) -> Option<Vec<u8>> {
    (record.predecessor_generation != 0).then(|| record.predecessor_digest.to_vec())
}

fn stored_predecessor_evidence(
    row: &sqlx::postgres::PgRow,
) -> std::result::Result<Option<Vec<u8>>, DurabilityError> {
    Ok(row.try_get("predecessor_digest")?)
}

pub fn uuid_text(value: &str) -> std::result::Result<[u8; 16], DurabilityError> {
    let hex: String = value.chars().filter(|c| *c != '-').collect();
    if hex.len() != 32 {
        return Err(DurabilityError::Unavailable);
    }
    let mut out = [0; 16];
    for (i, byte) in out.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16)
            .map_err(|_| DurabilityError::Unavailable)?;
    }
    Ok(out)
}

/// `None`: no live root. `Some(None)`: its interpretation is not current here.
pub(super) async fn read_root_interpretation_in_transaction(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    character: [u8; 16],
) -> std::result::Result<Option<Option<CharacterInterpretationV1>>, DurabilityError> {
    let row = sqlx::query(
        "SELECT profile_revision, ruleset_revision, content_revision, \
                starter_template_revision,uuid_send(world_id) AS world_bytes \
           FROM game_character_roots \
          WHERE character_id = encode($1,'hex')::uuid AND lifecycle = 1",
    )
    .bind(character.as_slice())
    .fetch_optional(&mut **tx)
    .await?;
    let Some(row) = row else {
        return Ok(None);
    };
    let text = |column: &str| -> std::result::Result<String, DurabilityError> {
        row.try_get(column)
            .map_err(|_| DurabilityError::InvalidStoredState)
    };
    let interpretation = CharacterInterpretationV1::new(
        &text("profile_revision")?,
        &text("ruleset_revision")?,
        &text("content_revision")?,
        &text("starter_template_revision")?,
    )
    .map_err(|_| DurabilityError::InvalidStoredState)?;
    // Keep the read and the durable mutation fence on the same narrow rule.
    let current = current_interpretation(tx).await?;
    let compatible = if let Some((_, current)) = current {
        let stored = interpretation.revisions();
        let latest = current.revisions();
        let world: Vec<u8> = row.try_get("world_bytes")?;
        stored[..3] == latest[..3]
            && starter_revision_is_current_or_registered(tx, &world, stored[3], latest[3]).await?
    } else {
        false
    };
    Ok(Some(compatible.then_some(interpretation)))
}

pub(super) async fn read_current_character_in_transaction(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    character: [u8; 16],
) -> std::result::Result<Option<CharacterAuthorityRecord>, DurabilityError> {
    let row = sqlx::query("SELECT r.account_id::text, r.character_id::text, r.world_id::text, r.character_revision::text, o.event_id::text, o.transaction_id::text, o.account_id::text AS creation_account_id, o.world_id::text AS creation_world_id FROM game_character_roots r JOIN game_character_creation_receipts o USING (character_id) WHERE r.character_id = encode($1,'hex')::uuid AND r.lifecycle = 1 AND NOT game_account_closure_detached(r.character_id)")
        .bind(character.as_slice()).fetch_optional(&mut **tx).await?;
    row.as_ref().map(decode_current_row).transpose()
}

/// In-transaction current read for a composition that already holds the
/// reconciled capability: asserts the sealed recovery fence in the caller's
/// transaction, then returns the active Character (lifecycle 1), if any.
pub(super) async fn load_current_character(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    recovery: &CharacterRecoveryFenceV1,
    character_id: [u8; 16],
) -> std::result::Result<Option<CharacterAuthorityRecord>, DurabilityError> {
    assert_recovery_fence(tx, recovery).await?;
    let row = sqlx::query("SELECT r.account_id::text, r.character_id::text, r.world_id::text, r.character_revision::text, o.event_id::text, o.transaction_id::text, o.account_id::text AS creation_account_id, o.world_id::text AS creation_world_id FROM game_character_roots r JOIN game_character_creation_receipts o USING (character_id) WHERE r.character_id = encode($1,'hex')::uuid AND r.lifecycle = 1 FOR SHARE OF r")
        .bind(character_id.as_slice())
        .fetch_optional(&mut **tx)
        .await?;
    row.as_ref().map(decode_current_row).transpose()
}

fn decode_current_row(
    row: &sqlx::postgres::PgRow,
) -> std::result::Result<CharacterAuthorityRecord, DurabilityError> {
    let account = uuid_text(row.try_get("account_id")?)?;
    let character = uuid_text(row.try_get("character_id")?)?;
    let world = uuid_text(row.try_get("world_id")?)?;
    let revision: String = row.try_get("character_revision")?;
    let revision = revision
        .parse::<u64>()
        .map_err(|_| DurabilityError::Unavailable)?;
    Ok(CharacterAuthorityRecord {
        account_id: AccountId::from_bytes(account).map_err(|_| DurabilityError::Unavailable)?,
        character_id: CharacterId::from_bytes(character)
            .map_err(|_| DurabilityError::Unavailable)?,
        world_id: WorldId::from_bytes(world).map_err(|_| DurabilityError::Unavailable)?,
        revision: CharacterRevision::new(revision).map_err(|_| DurabilityError::Unavailable)?,
        event_id: uuid_text(row.try_get("event_id")?)?,
        transaction_id: uuid_text(row.try_get("transaction_id")?)?,
        payload: encode_bootstrap(
            &uuid_text(row.try_get("creation_account_id")?)?,
            &character,
            &uuid_text(row.try_get("creation_world_id")?)?,
        ),
    })
}
fn read_record_row(
    row: &sqlx::postgres::PgRow,
    account: [u8; 16],
    world: [u8; 16],
) -> std::result::Result<CharacterAuthorityRecord, DurabilityError> {
    let character = uuid_text(row.try_get("character_id")?)?;
    Ok(CharacterAuthorityRecord {
        account_id: AccountId::from_bytes(account).map_err(|_| DurabilityError::Unavailable)?,
        character_id: CharacterId::from_bytes(character)
            .map_err(|_| DurabilityError::Unavailable)?,
        world_id: WorldId::from_bytes(world).map_err(|_| DurabilityError::Unavailable)?,
        revision: CharacterRevision::new(1).map_err(|_| DurabilityError::Unavailable)?,
        event_id: uuid_text(row.try_get("event_id")?)?,
        transaction_id: uuid_text(row.try_get("transaction_id")?)?,
        payload: encode_bootstrap(&account, &character, &world),
    })
}

/// Current (highest-revision) Game-owned Character interpretation, if any.
pub(super) async fn current_interpretation(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
) -> std::result::Result<Option<(i64, CharacterInterpretationV1)>, DurabilityError> {
    let Some(row) = sqlx::query(
        "SELECT interpretation_revision, profile_revision, ruleset_revision, content_revision, starter_template_revision \
           FROM game_character_interpretations ORDER BY interpretation_revision DESC LIMIT 1",
    )
    .fetch_optional(&mut **tx)
    .await?
    else {
        return Ok(None);
    };
    let text = |column: &str| -> std::result::Result<String, DurabilityError> {
        row.try_get(column)
            .map_err(|_| DurabilityError::InvalidStoredState)
    };
    let interpretation = CharacterInterpretationV1::new(
        &text("profile_revision")?,
        &text("ruleset_revision")?,
        &text("content_revision")?,
        &text("starter_template_revision")?,
    )
    .map_err(|_| DurabilityError::InvalidStoredState)?;
    let revision: i64 = row
        .try_get("interpretation_revision")
        .map_err(|_| DurabilityError::InvalidStoredState)?;
    Ok(Some((revision, interpretation)))
}

pub(super) fn uuid_string(value: &[u8; 16]) -> String {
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

/// Current allowed S1/S2 Platform account-security evidence for this exact
/// AccountId. The S2 floor retains the exact authenticated S1 body, which is
/// re-decoded against the registered source authority and the exact request
/// binding; it must allow the account inside the existing fresh window at
/// trusted Game time. The floor is share-locked, so a concurrent S2 advance
/// serializes with this commit. Absent, other-purpose or stale evidence is
/// not current evidence and never a fallback authorization.
async fn current_account_security_allows(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    account: &[u8; 16],
    now: i64,
) -> std::result::Result<bool, DurabilityError> {
    Ok(account_security(tx, account, now).await? == Security::Allowed)
}

/// Current account-security evidence for one AccountId at trusted Game time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Security {
    /// Current evidence allows the account.
    Allowed,
    /// Current evidence refuses the account: a definite answer.
    Refused,
    /// No current evidence (absent, other-purpose or stale): not an answer.
    Unknown,
}

/// [`current_account_security_allows`] with the definite refusal kept apart from
/// missing or stale evidence, for deciders that store a definite answer.
pub(super) async fn account_security(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    account: &[u8; 16],
    now: i64,
) -> std::result::Result<Security, DurabilityError> {
    let account_id = uuid_string(account);
    let Some(row) = sqlx::query(
        "SELECT source_authority, operation, source_revision, decision_identity, observed_at, semantic_facts
           FROM game_admin_lock_account_security_floor($1)",
    )
    .bind(format!("account:{account_id}"))
    .fetch_optional(&mut **tx)
    .await?
    else {
        return Ok(Security::Unknown);
    };
    let invalid = |_| DurabilityError::InvalidStoredState;
    let registered: String = row.try_get("source_authority").map_err(invalid)?;
    if row.try_get::<String, _>("operation").map_err(invalid)? != ACCOUNT_SECURITY_OPERATION {
        return Ok(Security::Unknown);
    }
    let revision: String = row.try_get("source_revision").map_err(invalid)?;
    let decision: String = row.try_get("decision_identity").map_err(invalid)?;
    let observed_at: i64 = row.try_get("observed_at").map_err(invalid)?;
    let body: Vec<u8> = row.try_get("semantic_facts").map_err(invalid)?;
    let request = Request::Account {
        recovery: false,
        account_id: &account_id,
        purpose: ACCOUNT_SECURITY_PURPOSE,
        scope: ACCOUNT_SECURITY_SCOPE,
    };
    let Ok(Response::Observed(observation)) = decode_response(&request, &registered, &body) else {
        return Ok(Security::Unknown);
    };
    if observation.source_revision.to_string() != revision
        || observation.decision_identity.as_str() != decision
        || observation.source_observed_at != observed_at
    {
        return Err(DurabilityError::InvalidStoredState);
    }
    let Facts::Account { allowed, .. } = observation.facts else {
        return Ok(Security::Unknown);
    };
    let deadline = i64::try_from(observation.clock_uncertainty_seconds)
        .ok()
        .and_then(|uncertainty| {
            observed_at
                .checked_add(ACCOUNT_SECURITY_FRESH_SECONDS)?
                .checked_sub(uncertainty)
        });
    if observed_at > now || deadline.is_none_or(|deadline| now > deadline) {
        return Ok(Security::Unknown);
    }
    Ok(if allowed {
        Security::Allowed
    } else {
        Security::Refused
    })
}

// UNION ALL arm order is irrelevant: the query checks only for the existence of an
// invalid row; chain continuity and latest state are joined by Character revision.
// Keep the composite arm aligned with the installed progression consistency guard.
// Its Premium and Prey descendants must not also appear as separate arms.
// The migration-expanded view includes premium, Cyclopedia, Atelier, Hazard, Prey,
// home town, Primal, Soul War, Rotten Blood and Arena receipts exactly once.
// Keep the additive view aligned with game_character_progression_consistency_guard.
// It includes premium and prey receipts, so neither may be repeated as another arm.
// Each arm names the first violating row it finds (LOGDBG-C): the receipt family, a closed
// violation kind and two revision numbers as text, never an identity.
const RECEIPT_CHAIN_TABLES: &[&str] = &[
    "game_bazaar_character_revision_chain",
    "game_character_bestiary_kill_receipts",
    "game_character_build_receipts",
    "game_character_charm_receipts",
    "game_character_death_receipts",
    "game_character_familiar_receipts",
    "game_character_hazard_revision_chain_rotten_blood_arena",
    "game_character_monk_state_receipts",
    "game_character_proficiency_receipts",
    "game_character_quest_receipts",
    "game_character_service_revision_chain",
    "game_character_stance_receipts",
    "game_character_wheel_receipts",
    "game_character_xp_receipts",
];

// Migration 0539 corrects declaration metadata without rewriting immutable receipts.
// Accept only its exact historical-to-current pair; live writers still require equality.
const DECLARATION_REVISION_MATCH_SQL: &str = "(x.declaration_revision = s.declaration_revision \
      OR (x.declaration_revision = 'character-progression-differences-v1-c6d0829911772c01b4a229a5bb0aa8f9' \
          AND s.declaration_revision = 'character-progression-differences-v1-aa9d260834741d235ba9bd77e14888bf'))";

// Only the unbound deletion arm of the service view has no policy revision.
const MISSING_PROGRESSION_SQL: &str =
    "(r.character_revision <> 1 AND s.character_id IS NULL AND NOT EXISTS (
         SELECT FROM chain x WHERE x.character_id = r.character_id
           AND x.committed_character_revision = r.character_revision AND x.policy_revision IS NULL
     ))";

// Migration 0539 changes only declaration metadata and preserves immutable receipts.
// Both receipt comparisons retain its exact legacy-to-current exception.
static CHARACTER_INTEGRITY_SQL: LazyLock<String> = LazyLock::new(|| {
    let chain = RECEIPT_CHAIN_TABLES
        .iter()
        .map(|table| {
            format!(
                "SELECT character_id, original_character_revision, committed_character_revision, \
                 level_before, level_after, experience_before, experience_after, \
                 profile_revision, ruleset_revision, content_revision, simulation_revision, \
                 evidence_revision, declaration_revision, policy_revision, reward_revision \
                 FROM {table}"
            )
        })
        .collect::<Vec<_>>()
        .join(" UNION ALL ");
    format!(
        "WITH chain AS ({chain}) \
         SELECT 1 FROM game_character_roots r \
           LEFT JOIN game_character_progression_state s USING (character_id) \
          WHERE {MISSING_PROGRESSION_SQL} \
             OR (s.character_id IS NOT NULL AND s.character_revision <> r.character_revision) \
         UNION ALL \
         SELECT 1 FROM game_character_progression_state s \
           LEFT JOIN game_character_roots r USING (character_id) \
          WHERE r.character_id IS NULL \
         UNION ALL \
         SELECT 1 FROM game_character_roots r \
           LEFT JOIN chain x USING (character_id) \
          GROUP BY r.character_id, r.character_revision \
         HAVING count(x.committed_character_revision)::numeric <> r.character_revision - 1 \
             OR count(DISTINCT x.committed_character_revision)::numeric \
                <> r.character_revision - 1 \
         UNION ALL \
         SELECT 1 FROM chain x \
           LEFT JOIN chain p \
             ON p.character_id = x.character_id \
            AND p.committed_character_revision = x.original_character_revision \
          WHERE (x.original_character_revision <> 1 AND p.committed_character_revision IS NULL) \
             OR (p.committed_character_revision IS NOT NULL AND \
                 (p.experience_after <> x.experience_before OR p.level_after <> x.level_before)) \
         UNION ALL \
         SELECT 1 FROM game_character_progression_state s \
           JOIN game_character_roots r USING (character_id) \
           LEFT JOIN chain x \
             ON x.character_id = s.character_id \
            AND x.committed_character_revision = s.character_revision \
          WHERE s.character_revision > 1 AND (x.committed_character_revision IS NULL \
             OR x.experience_after <> s.total_experience OR x.level_after <> s.level \
             OR x.profile_revision <> s.profile_revision \
             OR x.ruleset_revision <> s.ruleset_revision \
             OR x.content_revision <> s.content_revision \
             OR x.simulation_revision <> s.simulation_revision \
             OR x.evidence_revision <> s.evidence_revision \
             OR NOT {DECLARATION_REVISION_MATCH_SQL} \
             OR x.policy_revision <> s.policy_revision \
             OR x.reward_revision <> s.reward_revision) \
         UNION ALL \
         SELECT 1 FROM chain x \
           LEFT JOIN game_character_progression_state s USING (character_id) \
          WHERE (s.character_id IS NULL AND x.policy_revision IS NOT NULL) \
             OR x.committed_character_revision > s.character_revision \
             OR x.profile_revision <> s.profile_revision \
             OR x.ruleset_revision <> s.ruleset_revision \
             OR x.content_revision <> s.content_revision \
             OR x.simulation_revision <> s.simulation_revision \
             OR x.evidence_revision <> s.evidence_revision \
             OR NOT {DECLARATION_REVISION_MATCH_SQL} \
             OR x.policy_revision <> s.policy_revision \
             OR x.reward_revision <> s.reward_revision \
         LIMIT 1"
    )
});

// The existence check above is the hot path (every authority pass runs it). The
// diagnostic query below names the first violating row and runs only after the existence
// check found one, so reporting never slows a healthy pass (LOGDBG-C).
static CHARACTER_INTEGRITY_DIAGNOSTIC_SQL: LazyLock<String> = LazyLock::new(|| {
    let chain = RECEIPT_CHAIN_TABLES
        .iter()
        .map(|table| {
            format!(
                "SELECT '{table}'::text AS family, \
                 character_id, original_character_revision, committed_character_revision, \
                 level_before, level_after, experience_before, experience_after, \
                 profile_revision, ruleset_revision, content_revision, simulation_revision, \
                 evidence_revision, declaration_revision, policy_revision, reward_revision \
                 FROM {table}"
            )
        })
        .collect::<Vec<_>>()
        .join(" UNION ALL ");
    format!(
        "WITH chain AS ({chain}) \
         (SELECT 'game_character_progression_state' AS family, \
                 CASE WHEN s.character_id IS NULL THEN 'missing_typed_state' \
                      ELSE 'latest_mismatch' END AS violation, \
                 r.character_revision::text AS before, s.character_revision::text AS after \
            FROM game_character_roots r \
           LEFT JOIN game_character_progression_state s USING (character_id) \
          WHERE {MISSING_PROGRESSION_SQL} \
             OR (s.character_id IS NOT NULL AND s.character_revision <> r.character_revision) \
          LIMIT 1) \
         UNION ALL \
         (SELECT 'game_character_progression_state', 'orphan_state', \
                 NULL::text, s.character_revision::text \
            FROM game_character_progression_state s \
           LEFT JOIN game_character_roots r USING (character_id) \
          WHERE r.character_id IS NULL \
          LIMIT 1) \
         UNION ALL \
         (SELECT 'receipt_chain', \
                 CASE WHEN count(x.committed_character_revision) \
                           <> count(DISTINCT x.committed_character_revision) \
                      THEN 'fork' ELSE 'gap' END, \
                 count(x.committed_character_revision)::text, r.character_revision::text \
            FROM game_character_roots r \
           LEFT JOIN chain x USING (character_id) \
          GROUP BY r.character_id, r.character_revision \
         HAVING count(x.committed_character_revision)::numeric <> r.character_revision - 1 \
             OR count(DISTINCT x.committed_character_revision)::numeric \
                <> r.character_revision - 1 \
          LIMIT 1) \
         UNION ALL \
         (SELECT x.family, \
                 CASE WHEN p.committed_character_revision IS NULL THEN 'gap' ELSE 'fork' END, \
                 x.original_character_revision::text, x.committed_character_revision::text \
            FROM chain x \
           LEFT JOIN chain p \
             ON p.character_id = x.character_id \
            AND p.committed_character_revision = x.original_character_revision \
          WHERE (x.original_character_revision <> 1 AND p.committed_character_revision IS NULL) \
             OR (p.committed_character_revision IS NOT NULL AND \
                 (p.experience_after <> x.experience_before OR p.level_after <> x.level_before)) \
          LIMIT 1) \
         UNION ALL \
         (SELECT COALESCE(x.family, 'game_character_progression_state'), 'latest_mismatch', \
                 x.committed_character_revision::text, s.character_revision::text \
            FROM game_character_progression_state s \
           JOIN game_character_roots r USING (character_id) \
           LEFT JOIN chain x \
             ON x.character_id = s.character_id \
            AND x.committed_character_revision = s.character_revision \
          WHERE s.character_revision > 1 AND (x.committed_character_revision IS NULL \
             OR x.experience_after <> s.total_experience OR x.level_after <> s.level \
             OR x.profile_revision <> s.profile_revision \
             OR x.ruleset_revision <> s.ruleset_revision \
             OR x.content_revision <> s.content_revision \
             OR x.simulation_revision <> s.simulation_revision \
             OR x.evidence_revision <> s.evidence_revision \
             OR NOT (x.declaration_revision = s.declaration_revision \
                     OR (x.declaration_revision = 'character-progression-differences-v1-c6d0829911772c01b4a229a5bb0aa8f9' \
                         AND s.declaration_revision = 'character-progression-differences-v1-aa9d260834741d235ba9bd77e14888bf')) \
             OR x.policy_revision <> s.policy_revision \
             OR x.reward_revision <> s.reward_revision) \
          LIMIT 1) \
         UNION ALL \
         (SELECT x.family, \
                 CASE WHEN s.character_id IS NULL THEN 'missing_typed_state' \
                      ELSE 'latest_mismatch' END, \
                 x.committed_character_revision::text, s.character_revision::text \
            FROM chain x \
           LEFT JOIN game_character_progression_state s USING (character_id) \
          WHERE (s.character_id IS NULL AND x.policy_revision IS NOT NULL) \
             OR x.committed_character_revision > s.character_revision \
             OR x.profile_revision <> s.profile_revision \
             OR x.ruleset_revision <> s.ruleset_revision \
             OR x.content_revision <> s.content_revision \
             OR x.simulation_revision <> s.simulation_revision \
             OR x.evidence_revision <> s.evidence_revision \
             OR NOT (x.declaration_revision = s.declaration_revision \
                     OR (x.declaration_revision = 'character-progression-differences-v1-c6d0829911772c01b4a229a5bb0aa8f9' \
                         AND s.declaration_revision = 'character-progression-differences-v1-aa9d260834741d235ba9bd77e14888bf')) \
             OR x.policy_revision <> s.policy_revision \
             OR x.reward_revision <> s.reward_revision \
          LIMIT 1) \
         LIMIT 1"
    )
});

enum CharacterAuthorityCheck {
    RecoveryFence,
    OfflineTraining,
    NpcPurchase,
    Creation,
    Bazaar,
    RevisionChain,
    Appearance,
    BuildChain,
    ProficiencyHistory,
    FamiliarChain,
    SpellFamiliarGroup,
    SpellItemChain,
    AuditPayload,
}

impl CharacterAuthorityCheck {
    const fn as_str(&self) -> &'static str {
        match self {
            Self::RecoveryFence => "recovery_fence",
            Self::OfflineTraining => "offline_training",
            Self::NpcPurchase => "npc_purchase",
            Self::Creation => "creation",
            Self::Bazaar => "bazaar",
            Self::RevisionChain => "revision_chain",
            Self::Appearance => "appearance",
            Self::BuildChain => "build_chain",
            Self::ProficiencyHistory => "proficiency_history",
            Self::FamiliarChain => "familiar_chain",
            Self::SpellFamiliarGroup => "spell_familiar_group",
            Self::SpellItemChain => "spell_item_chain",
            Self::AuditPayload => "audit_payload",
        }
    }
}

fn observe_character_authority_check<T>(
    stage: CharacterAuthorityCheck,
    result: std::result::Result<T, DurabilityError>,
) -> std::result::Result<T, DurabilityError> {
    result.inspect_err(|_| {
        oteryn_error_codes::emit(
            "oteryn-game-server",
            &oteryn_error_codes::Line::new(
                oteryn_error_codes::Level::Warn,
                "durability",
                "character_authority_check_failed",
            )
            .field(
                "stage",
                oteryn_error_codes::FieldValue::Owned(stage.as_str().to_owned()),
            ),
        );
    })
}

/// The first row [`CHARACTER_INTEGRITY_DIAGNOSTIC_SQL`] finds in violation, without identities.
#[derive(Debug, PartialEq, Eq)]
struct RevisionChainViolation {
    family: String,
    violation: String,
    before: Option<String>,
    after: Option<String>,
}

impl RevisionChainViolation {
    fn from_row(row: &sqlx::postgres::PgRow) -> Self {
        // Diagnostics only: an unreadable column is reported as absent, never as an error.
        let text = |column: &str| row.try_get::<Option<String>, _>(column).ok().flatten();
        Self {
            family: text("family").unwrap_or_default(),
            violation: text("violation").unwrap_or_default(),
            before: text("before"),
            after: text("after"),
        }
    }

    fn line(&self) -> oteryn_error_codes::Line<'_> {
        let token = oteryn_error_codes::FieldValue::Token;
        oteryn_error_codes::Line::new(
            oteryn_error_codes::Level::Warn,
            "durability",
            "character_revision_chain_violation",
        )
        .field("family", token(&self.family))
        .field("violation", token(&self.violation))
        .field("before", token(self.before.as_deref().unwrap_or("none")))
        .field("after", token(self.after.as_deref().unwrap_or("none")))
    }
}

/// The revision-chain arm of [`verify_character_integrity`]: the same rows fail as before, and
/// the first one found is reported (LOGDBG-C).
async fn verify_revision_chain(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
) -> std::result::Result<Option<RevisionChainViolation>, DurabilityError> {
    if sqlx::query(CHARACTER_INTEGRITY_SQL.as_str())
        .fetch_optional(&mut **tx)
        .await?
        .is_none()
    {
        return Ok(None);
    }
    let violation = Some(
        sqlx::query(CHARACTER_INTEGRITY_DIAGNOSTIC_SQL.as_str())
            .fetch_optional(&mut **tx)
            .await?
            .map_or_else(
                || RevisionChainViolation {
                    family: String::new(),
                    violation: String::new(),
                    before: None,
                    after: None,
                },
                |row| RevisionChainViolation::from_row(&row),
            ),
    );
    if let Some(violation) = &violation {
        oteryn_error_codes::emit("oteryn-game-server", &violation.line());
    }
    Ok(violation)
}

/// Complete first-slice integrity: each root has exactly one creation receipt, from the
/// operator bootstrap with its reconstructed intent binding or from a committed create
/// command (migration 0087), and no operation identity is in both receipt tables; every retained audit event binds to that
/// receipt and root with an intact payload hash. Expired events may be absent.
/// The retained intent source high-water exists exactly when a receipt exists
/// and equals the newest receipt's decision, so a restore can neither drop nor
/// regress it (absence is never initialized to zero).
async fn verify_character_integrity(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    definitions: Option<&dyn super::character_proficiency::ProficiencyDefinitions>,
) -> std::result::Result<(), DurabilityError> {
    observe_character_authority_check(
        CharacterAuthorityCheck::OfflineTraining,
        super::offline_training_state::verify(tx).await,
    )?;
    observe_character_authority_check(
        CharacterAuthorityCheck::NpcPurchase,
        super::npc_purchase::verify_purchase_integrity(tx).await,
    )?;
    observe_character_authority_check(
        CharacterAuthorityCheck::Creation,
        creation_integrity::verify(tx).await,
    )?;
    observe_character_authority_check(
        CharacterAuthorityCheck::Bazaar,
        super::bazaar::recovery::verify(tx).await,
    )?;
    // P03 progression is optional at revision one because initialization is a
    // separate owner.  Once a Character advances, typed state and a complete,
    // gap-free immutable receipt chain must explain the global revision and the
    // current state.  The chain has one receipt per revision of any kind: XP
    // award (0009), death (0016), stance (0017), Bestiary kill (0019), charm
    // command (0020), monk state save (0026), build change (0030), proficiency
    // (0032), familiar state change (0033) or quest transition (0056), each
    // `before` equal to its predecessor's `after` across kinds.  The bootstrap
    // receipt remains bound to initial revision 1.
    observe_character_authority_check(
        CharacterAuthorityCheck::RevisionChain,
        verify_revision_chain(tx)
            .await
            .and_then(|violation| violation.map_or(Ok(()), |_| Err(DurabilityError::Unavailable))),
    )?;
    observe_character_authority_check(
        CharacterAuthorityCheck::Appearance,
        super::character_appearance::verify_character_appearance_integrity(tx)
            .await
            .map_err(|error| match error {
                super::character_appearance::AppearanceReadError::InvalidStoredState => {
                    DurabilityError::InvalidStoredState
                }
                super::character_appearance::AppearanceReadError::Storage(error) => error.into(),
            }),
    )?;
    observe_character_authority_check(
        CharacterAuthorityCheck::BuildChain,
        verify_character_build_chain(tx).await,
    )?;
    observe_character_authority_check(
        CharacterAuthorityCheck::ProficiencyHistory,
        verify_all_character_proficiency_histories(tx, definitions).await,
    )?;
    observe_character_authority_check(
        CharacterAuthorityCheck::FamiliarChain,
        super::character_familiar::verify_familiar_chain(tx).await,
    )?;
    observe_character_authority_check(
        CharacterAuthorityCheck::SpellFamiliarGroup,
        super::spell_familiar_group::verify_familiar_group(tx).await,
    )?;
    observe_character_authority_check(
        CharacterAuthorityCheck::SpellItemChain,
        super::spell_item_transaction::verify_spell_item_chain(tx).await,
    )?;
    observe_character_authority_check(
        CharacterAuthorityCheck::AuditPayload,
        verify_character_audit_payloads(tx).await,
    )
}

async fn verify_character_audit_payloads(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
) -> std::result::Result<(), DurabilityError> {
    // A self-consistent hash is not semantic evidence: every retained payload
    // must encode the immutable creation identities.
    let mut after = String::from("00000000-0000-0000-0000-000000000000");
    loop {
        let rows = sqlx::query(
            "SELECT a.event_id::text, a.payload, c.account_id::text, r.character_id::text, c.world_id::text \
               FROM game_character_audit_outbox a JOIN game_character_roots r USING (character_id) JOIN game_character_creation_receipts c ON c.event_id=a.event_id \
              WHERE a.event_id > $1::uuid ORDER BY a.event_id LIMIT 256",
        )
        .bind(&after)
        .fetch_all(&mut **tx)
        .await?;
        let Some(last) = rows.last() else {
            return Ok(());
        };
        after = last.try_get("event_id")?;
        for row in &rows {
            // Typed identities: UUIDv7 version and RFC variant, not raw bytes.
            let account = AccountId::from_bytes(uuid_text(row.try_get("account_id")?)?)
                .map_err(|_| DurabilityError::Unavailable)?;
            let character = CharacterId::from_bytes(uuid_text(row.try_get("character_id")?)?)
                .map_err(|_| DurabilityError::Unavailable)?;
            let world = WorldId::from_bytes(uuid_text(row.try_get("world_id")?)?)
                .map_err(|_| DurabilityError::Unavailable)?;
            let expected =
                encode_bootstrap(account.as_bytes(), character.as_bytes(), world.as_bytes());
            if row.try_get::<Vec<u8>, _>("payload")? != expected {
                return Err(DurabilityError::Unavailable);
            }
        }
    }
}

// Private complete-gate candidate only. Admission must account for every WP relation,
// including orphan lines/current rows, rather than inferring membership from headers alone.
async fn verify_all_character_proficiency_histories(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    definitions: Option<&dyn super::character_proficiency::ProficiencyDefinitions>,
) -> std::result::Result<(), DurabilityError> {
    let mut after: Option<String> = None;
    loop {
        let rows = sqlx::query(
            "WITH characters AS ( \
               SELECT character_id FROM game_character_proficiency_receipts \
               UNION SELECT character_id FROM game_character_proficiency_receipt_lines \
               UNION SELECT character_id FROM game_character_proficiency \
               UNION SELECT character_id FROM game_character_proficiency_modification_terminals) \
             SELECT character_id::text AS character FROM characters \
              WHERE ($1::uuid IS NULL OR character_id > $1::uuid) ORDER BY character_id LIMIT 256",
        )
        .bind(after.as_deref())
        .fetch_all(&mut **tx)
        .await?;
        let Some(last) = rows.last() else {
            return Ok(());
        };
        after = Some(last.try_get("character")?);
        for row in &rows {
            let character = CharacterId::from_bytes(uuid_text(row.try_get("character")?)?)
                .map_err(|_| DurabilityError::Unavailable)?;
            verify_character_proficiency_history_with_definitions(tx, character, definitions)
                .await
                .map_err(|error| {
                    if matches!(error, DurabilityError::InvalidStoredState) {
                        DurabilityError::Unavailable
                    } else {
                        error
                    }
                })?;
        }
    }
}

/// PROF-1 retained storage/history verifier for the local complete-gate candidate.
/// Checks retained storage/history only. Neither canonical content nor current authority is
/// inferred from receipts. Missing retained migration mappings fail Unavailable in the codec.
pub(super) async fn verify_character_proficiency_history_with_definitions(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    character: CharacterId,
    definitions: Option<&dyn super::character_proficiency::ProficiencyDefinitions>,
) -> std::result::Result<Vec<super::character_proficiency::StoredProficiencyTrack>, DurabilityError>
{
    let tracks = verify_character_proficiency_receipt_history(tx, character, definitions).await?;
    // PROFICIENCY-1B §9: modification rows, lines and terminal records.
    super::character_proficiency_modification::verify_modification_history(tx, character).await?;
    Ok(tracks)
}

/// The 0032 receipt, line and track history alone, without 0055's modification tables.
pub(super) async fn verify_character_proficiency_receipt_history(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    character: CharacterId,
    definitions: Option<&dyn super::character_proficiency::ProficiencyDefinitions>,
) -> std::result::Result<Vec<super::character_proficiency::StoredProficiencyTrack>, DurabilityError>
{
    let invalid = sqlx::query(
        "SELECT 1 FROM game_character_proficiency_receipts h \
         LEFT JOIN game_character_roots r USING (character_id) \
         WHERE h.character_id=encode($1,'hex')::uuid AND (r.character_id IS NULL \
          OR h.original_character_revision<1 OR h.committed_character_revision<>h.original_character_revision+1 \
          OR h.committed_character_revision>r.character_revision \
          OR (get_byte(uuid_send(h.proficiency_occurrence_id),6)>>4)<>7 \
          OR (get_byte(uuid_send(h.proficiency_occurrence_id),8)&192)<>128 \
          OR h.cause NOT IN ('training','perk_selection','migration','perk_modification','catalyst') \
          OR octet_length(h.command_binding) NOT BETWEEN 1 AND 1024 OR octet_length(h.policy_digest)<>32 \
          OR h.level_before NOT BETWEEN 1 AND 4294967295 OR h.level_after<>h.level_before \
          OR h.experience_before<0 OR h.experience_after<>h.experience_before OR h.committed_at<0 \
          OR EXISTS (SELECT 1 FROM unnest(ARRAY[h.profile_revision,h.ruleset_revision,h.content_revision, \
              h.simulation_revision,h.evidence_revision,h.declaration_revision,h.policy_revision,h.reward_revision]) v \
              WHERE v IS NULL OR v !~ '^[A-Za-z0-9][A-Za-z0-9._:-]{0,127}$') \
          OR (SELECT count(*) FROM game_character_proficiency_receipt_lines l \
              WHERE l.proficiency_occurrence_id=h.proficiency_occurrence_id)=0 \
          OR (h.cause IN ('perk_selection','perk_modification','catalyst') AND (SELECT count(*) FROM game_character_proficiency_receipt_lines l \
              WHERE l.proficiency_occurrence_id=h.proficiency_occurrence_id)<>1)) \
         UNION ALL SELECT 1 FROM game_character_proficiency_receipt_lines l \
          LEFT JOIN game_character_proficiency_receipts h USING (proficiency_occurrence_id) \
          WHERE (l.character_id=encode($1,'hex')::uuid OR h.character_id=encode($1,'hex')::uuid) \
           AND (h.proficiency_occurrence_id IS NULL OR l.character_id IS DISTINCT FROM h.character_id \
             OR l.committed_character_revision IS DISTINCT FROM h.committed_character_revision \
             OR l.cause IS DISTINCT FROM h.cause) LIMIT 1"
    ).bind(character.as_bytes().as_slice()).fetch_optional(&mut **tx).await?;
    if invalid.is_some() {
        return Err(DurabilityError::InvalidStoredState);
    }
    super::character_proficiency::read::verify_track_history(tx, character, definitions).await
}

/// CHAR-BUILD-1 (A13 §4.2, #1271 F4) build state, checked by name at admission:
/// build-chain continuity (each build receipt, and each death receipt with build
/// fields, starts from its predecessor's `after`, or from the immutable creation vocation
/// (historically `none`), magic
/// level (0, 0) and every skill at (10, 0) for the first), and the build row equal
/// to the latest build-carrying receipt (values, revision, occurrence), absent when
/// there is none. The death receipt's build fields are covered by both checks.
async fn verify_character_build_chain(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
) -> std::result::Result<(), DurabilityError> {
    sqlx::query(
        "WITH build_chain AS ( \
           SELECT character_id, build_occurrence_id AS occurrence_id, \
                  committed_character_revision, \
                  vocation_before, magic_level_before, mana_spent_before, \
                  fist_level_before, fist_tries_before, club_level_before, \
                  club_tries_before, sword_level_before, sword_tries_before, \
                  axe_level_before, axe_tries_before, distance_level_before, \
                  distance_tries_before, shielding_level_before, \
                  shielding_tries_before, fishing_level_before, fishing_tries_before, \
                  vocation_after, magic_level_after, mana_spent_after, \
                  fist_level_after, fist_tries_after, club_level_after, \
                  club_tries_after, sword_level_after, sword_tries_after, \
                  axe_level_after, axe_tries_after, distance_level_after, \
                  distance_tries_after, shielding_level_after, shielding_tries_after, \
                  fishing_level_after, fishing_tries_after \
             FROM game_character_build_receipts \
           UNION ALL SELECT character_id, death_occurrence_id, committed_character_revision, \
                  vocation, magic_level_before, mana_spent_before, fist_level_before, \
                  fist_tries_before, club_level_before, club_tries_before, \
                  sword_level_before, sword_tries_before, axe_level_before, \
                  axe_tries_before, distance_level_before, distance_tries_before, \
                  shielding_level_before, shielding_tries_before, fishing_level_before, \
                  fishing_tries_before, \
                  vocation, magic_level_after, mana_spent_after, fist_level_after, \
                  fist_tries_after, club_level_after, club_tries_after, \
                  sword_level_after, sword_tries_after, axe_level_after, \
                  axe_tries_after, distance_level_after, distance_tries_after, \
                  shielding_level_after, shielding_tries_after, fishing_level_after, \
                  fishing_tries_after \
             FROM game_character_death_receipts WHERE vocation IS NOT NULL), \
         ordered AS ( \
           SELECT c.*, row_number() OVER w AS position, \
                  count(*) OVER (PARTITION BY c.character_id) AS transitions \
             FROM build_chain c \
           WINDOW w AS (PARTITION BY c.character_id ORDER BY c.committed_character_revision)) \
         SELECT 1 FROM ordered o \
           LEFT JOIN ordered p ON p.character_id = o.character_id \
                              AND p.position = o.position - 1 \
          WHERE (p.position IS NULL AND (o.vocation_before, o.magic_level_before, o.mana_spent_before, \
                  o.fist_level_before, o.fist_tries_before, o.club_level_before, \
                  o.club_tries_before, o.sword_level_before, o.sword_tries_before, \
                  o.axe_level_before, o.axe_tries_before, o.distance_level_before, \
                  o.distance_tries_before, o.shielding_level_before, \
                  o.shielding_tries_before, o.fishing_level_before, \
                  o.fishing_tries_before) \
                 IS DISTINCT FROM ((SELECT coalesce(creation_vocation,'none') FROM game_character_roots WHERE character_id=o.character_id), 0, 0, 10, 0, 10, 0, 10, 0, 10, 0, 10, 0, 10, 0, 10, 0)) \
             OR (p.position IS NOT NULL AND (o.vocation_before, o.magic_level_before, o.mana_spent_before, \
                  o.fist_level_before, o.fist_tries_before, o.club_level_before, \
                  o.club_tries_before, o.sword_level_before, o.sword_tries_before, \
                  o.axe_level_before, o.axe_tries_before, o.distance_level_before, \
                  o.distance_tries_before, o.shielding_level_before, \
                  o.shielding_tries_before, o.fishing_level_before, \
                  o.fishing_tries_before) \
                 IS DISTINCT FROM (p.vocation_after, p.magic_level_after, p.mana_spent_after, \
                  p.fist_level_after, p.fist_tries_after, p.club_level_after, \
                  p.club_tries_after, p.sword_level_after, p.sword_tries_after, \
                  p.axe_level_after, p.axe_tries_after, p.distance_level_after, \
                  p.distance_tries_after, p.shielding_level_after, \
                  p.shielding_tries_after, p.fishing_level_after, \
                  p.fishing_tries_after)) \
         UNION ALL \
         SELECT 1 FROM ordered o \
           LEFT JOIN game_character_build_state r USING (character_id) \
          WHERE o.position = o.transitions \
            AND (r.character_id IS NULL \
                 OR r.committed_character_revision <> o.committed_character_revision \
                 OR r.last_build_occurrence_id <> o.occurrence_id \
                 OR (r.vocation, r.magic_level, r.mana_spent, r.fist_level, r.fist_tries, \
                  r.club_level, r.club_tries, r.sword_level, r.sword_tries, \
                  r.axe_level, r.axe_tries, r.distance_level, r.distance_tries, \
                  r.shielding_level, r.shielding_tries, r.fishing_level, \
                  r.fishing_tries) \
                    IS DISTINCT FROM (o.vocation_after, o.magic_level_after, o.mana_spent_after, \
                  o.fist_level_after, o.fist_tries_after, o.club_level_after, \
                  o.club_tries_after, o.sword_level_after, o.sword_tries_after, \
                  o.axe_level_after, o.axe_tries_after, o.distance_level_after, \
                  o.distance_tries_after, o.shielding_level_after, \
                  o.shielding_tries_after, o.fishing_level_after, \
                  o.fishing_tries_after)) \
         UNION ALL \
         SELECT 1 FROM game_character_build_state r \
          WHERE NOT EXISTS (SELECT 1 FROM build_chain c WHERE c.character_id = r.character_id) \
            AND NOT game_character_creation_build_seed(r.character_id) \
         UNION ALL \
         SELECT 1 FROM game_character_roots r WHERE r.creation_vocation IS NOT NULL \
           AND NOT EXISTS (SELECT 1 FROM game_character_build_state b WHERE b.character_id=r.character_id) \
         LIMIT 1",
    )
    .fetch_optional(&mut **tx)
    .await?
    .map_or(Ok(()), |_| Err(DurabilityError::Unavailable))
}

/// The database's current admission must be exactly the predecessor the external
/// successor retains: the digest covers every field, including the admission's
/// own predecessor digest, so the whole chain is bound.
async fn assert_predecessor_admission(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    record: &CharacterRecoveryFenceV1,
) -> std::result::Result<(), DurabilityError> {
    let row = sqlx::query("SELECT authority_scope_id, recovery_generation::text, recovery_event_id::text, predecessor_generation::text, predecessor_digest, issued_at::text, issuer_identity FROM game_character_recovery_admissions a ORDER BY a.recovery_generation DESC LIMIT 1")
        .fetch_optional(&mut **tx)
        .await?
        .ok_or(DurabilityError::Unavailable)?;
    let number = |name: &str| -> std::result::Result<u64, DurabilityError> {
        row.try_get::<String, _>(name)?
            .parse::<u64>()
            .map_err(|_| DurabilityError::Unavailable)
    };
    let digest: Option<Vec<u8>> = row.try_get("predecessor_digest")?;
    let predecessor = CharacterRecoveryFenceV1 {
        authority_scope_id: row.try_get("authority_scope_id")?,
        recovery_generation: number("recovery_generation")?,
        recovery_event_id: uuid_text(row.try_get("recovery_event_id")?)?,
        predecessor_generation: number("predecessor_generation")?,
        predecessor_digest: match digest {
            None => [0; 32],
            Some(bytes) => bytes.try_into().map_err(|_| DurabilityError::Unavailable)?,
        },
        issued_at: number("issued_at")?,
        issuer_identity: row.try_get("issuer_identity")?,
    };
    if predecessor.recovery_generation != record.predecessor_generation
        || predecessor.authority_scope_id != record.authority_scope_id
        || predecessor.issuer_identity != record.issuer_identity
        || recovery_record_digest(&predecessor).map_err(|_| DurabilityError::Unavailable)?
            != record.predecessor_digest
    {
        return Err(DurabilityError::Unavailable);
    }
    Ok(())
}

#[cfg(test)]
#[path = "character_authority/revision_chain_tests.rs"]
mod revision_chain_tests;

#[cfg(test)]
mod build_id_tests;

#[cfg(test)]
mod inventory_tests {
    use super::RECEIPT_CHAIN_TABLES;

    #[test]
    fn receipt_chain_tables_are_sorted_and_unique() {
        assert!(
            RECEIPT_CHAIN_TABLES
                .windows(2)
                .all(|pair| pair[0] < pair[1])
        );
    }
}
