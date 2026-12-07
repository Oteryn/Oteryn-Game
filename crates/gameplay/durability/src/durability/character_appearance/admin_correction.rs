//! GPO-8 Character Appearance owner. The ADM executor supplies independent
//! live Character custody and enlists current effect authorization in this transaction.
use super::*;
use crate::domain::AccountId;
use crate::domain::appearance::EarnedCosmetics;
use crate::foundation::WorldId;
use serde::Serialize;
use sqlx::{PgConnection, Postgres, Transaction, types::Uuid};
use std::future::Future;

#[derive(Debug, Clone)]
pub struct OutfitCorrectionIntent {
    /// Authenticated stable issuer identity across signing-key rotation.
    pub issuer_id: String,
    pub operation_id: Uuid,
    pub admin_id: String,
    pub account_id: AccountId,
    pub character_id: CharacterId,
    pub world_id: WorldId,
    /// Canonical signed business intent. Delivery metadata is excluded.
    pub signed_intent_digest: [u8; 32],
    pub reason_code: String,
    pub case_ref: String,
    pub evidence_ref: String,
    pub issued_at_ms: i64,
    pub expires_at_ms: i64,
    pub content_revision: String,
    pub expected_appearance_revision: CharacterRevision,
    pub expected_entitlement_revision: String,
    pub selection: AppearanceSelection<String>,
}

/// GPO-0 effect authorization seam. The caller must check current actor, permission,
/// exact target scope and delivery ownership under locks retained through COMMIT.
/// A stored or presented request is insufficient evidence of a current grant.
/// The optional receipt lets the executor enlist its effect ledger for a new commit.
pub trait OutfitEffectAuthorization: Send + Sync {
    fn recheck(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        intent: &OutfitCorrectionIntent,
        effect: OutfitAuthorizationEffect<'_>,
    ) -> impl Future<Output = Result<bool, DurabilityError>> + Send;
}

pub enum OutfitAuthorizationEffect<'a> {
    Commit(&'a OutfitCorrectionReceipt),
    ReadReceipt,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutfitCorrectionReceipt {
    /// Restricted audit/reversal reference to the native receipt's complete before image.
    pub snapshot_ref: Uuid,
    pub appearance_revision: CharacterRevision,
    pub character_revision: CharacterRevision,
    pub projection_revision: u64,
    pub display_look: AppearanceSelection<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutfitCorrectionRefusal {
    InvalidInput,
    Forbidden,
    TargetMismatch,
    Expired,
    IdempotencyConflict,
    StaleRevision,
    OutfitUnknown,
    CombinationInvalid,
    NotEntitled,
    Busy,
    NotReversible,
}

#[derive(Debug, PartialEq, Eq)]
pub enum OutfitCorrectionOutcome {
    NotIssued(OutfitCorrectionRefusal),
    ReadFailed,
    IssuedUnknown,
    Committed(OutfitCorrectionReceipt),
}

impl OutfitCorrectionIntent {
    fn digest(&self) -> Result<[u8; 32], DurabilityError> {
        // Bind the owner input as well as the canonical ADM intent so an adapter
        // cannot accidentally look up one intent and pass different effect data.
        digest(&(
            self.signed_intent_digest,
            &self.admin_id,
            self.account_id.as_bytes(),
            self.character_id.as_bytes(),
            self.world_id.as_bytes(),
            &self.reason_code,
            &self.case_ref,
            &self.evidence_ref,
            &self.content_revision,
            self.expected_appearance_revision.get(),
            &self.expected_entitlement_revision,
            &self.selection,
        ))
    }

    fn valid(&self) -> bool {
        let bounded = |value: &str| {
            !value.trim().is_empty() && value.len() <= 128 && !value.chars().any(char::is_control)
        };
        self.operation_id.get_version_num() == 7
            && self.operation_id.as_bytes()[8] & 0xc0 == 0x80
            && [
                &self.issuer_id,
                &self.admin_id,
                &self.reason_code,
                &self.case_ref,
                &self.evidence_ref,
            ]
            .into_iter()
            .all(|value| bounded(value))
            && valid_provenance(&self.content_revision)
            && self
                .expires_at_ms
                .checked_sub(self.issued_at_ms)
                .is_some_and(|ms| (1..=300_000).contains(&ms))
    }
}

fn digest(value: &impl Serialize) -> Result<[u8; 32], DurabilityError> {
    let bytes = serde_json::to_vec(value).map_err(|_| DurabilityError::InvalidStoredState)?;
    Ok(Sha256::digest(bytes).into())
}

/// Versioned cut of the applicable Game grant facts, independent of query ordering.
pub fn outfit_entitlement_revision(facts: &[(String, String)]) -> Result<String, DurabilityError> {
    use std::fmt::Write as _;
    let mut facts: Vec<_> = facts.iter().collect();
    facts.sort_unstable();
    facts.dedup();
    let mut revision = String::from("sha256:");
    for byte in digest(&facts)? {
        write!(revision, "{byte:02x}").map_err(|_| DurabilityError::InvalidStoredState)?;
    }
    Ok(revision)
}

impl DurabilityRoot {
    /// Apply an R2 correction under the existing live Channel session fence.
    /// Historical replay only returns the original disposition and cannot mutate the Character.
    pub async fn commit_admin_outfit_correction<C, A>(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterGameplayFence,
        intent: OutfitCorrectionIntent,
        validation: AppearanceValidationContext<C>,
        mut effect_authorization: A,
    ) -> OutfitCorrectionOutcome
    where
        C: AppearanceContent<String> + Send + Sync + 'static,
        A: OutfitEffectAuthorization,
    {
        use OutfitCorrectionOutcome as Outcome;
        use OutfitCorrectionRefusal as Refusal;
        if !intent.valid() {
            return Outcome::NotIssued(Refusal::InvalidInput);
        }
        if fence.character_id != intent.character_id
            || fence.runtime_scope.world_id() != intent.world_id
        {
            return Outcome::NotIssued(Refusal::TargetMismatch);
        }
        let Ok(recovery) = authority.record_for(self) else {
            return Outcome::NotIssued(Refusal::Busy);
        };
        let pass = match self.checkout_semantic_pass().checkout_outcome() {
            crate::durability::CheckoutOutcome::Acquired(pass) => pass,
            crate::durability::CheckoutOutcome::Busy(_) => {
                return Outcome::NotIssued(Refusal::Busy);
            }
            crate::durability::CheckoutOutcome::Failed(_) => return Outcome::ReadFailed,
        };
        let node = node.clone();
        let result = pass
            .run_before_pool_return(
                &mut effect_authorization,
                move |holder, deadline, effect_authorization| {
                    Box::pin(async move {
                        let mut tx = begin_semantic_transaction(holder, deadline).await?;
                        assert_recovery_fence(&mut tx, &recovery).await?;
                        let binding = intent.digest()?;
                        sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended($1,0))")
                            .bind(format!(
                                "oteryn:admin-outfit:{}:{}",
                                intent.issuer_id, intent.operation_id
                            ))
                            .execute(&mut *tx)
                            .await?;
                        if let Some(outcome) =
                            retained(&mut tx, &intent, &binding, effect_authorization).await?
                        {
                            if matches!(outcome, Outcome::Committed(_)) {
                                // Retain the authorization provider's reconciliation read audit
                                // before disclosing the original receipt.
                                commit_semantic_transaction(tx, deadline).await?;
                            }
                            return Ok(outcome);
                        }
                        if !in_window(&mut tx, &intent).await? {
                            return Ok(Outcome::NotIssued(Refusal::Expired));
                        }
                        if fence.character_lease_generation == 0
                            || !matches!(fence.runtime_scope, RuntimeScopeRefV1::Channel { .. })
                        {
                            return Ok(Outcome::NotIssued(Refusal::Busy));
                        }
                        lock_admission_relations(&mut tx).await?;
                        let Ok(root) = assert_gameplay_fence(&mut tx, &fence, &node).await? else {
                            return Ok(Outcome::NotIssued(Refusal::Busy));
                        };
                        let receipt =
                            match stage(&mut tx, &intent, &fence, &root, validation, &binding)
                                .await?
                            {
                                Ok(receipt) => receipt,
                                Err(code) => return Ok(Outcome::NotIssued(code)),
                            };
                        if !effect_authorization
                            .recheck(
                                &mut tx,
                                &intent,
                                OutfitAuthorizationEffect::Commit(&receipt),
                            )
                            .await?
                        {
                            return Ok(Outcome::NotIssued(Refusal::Forbidden));
                        }
                        if !in_window(&mut tx, &intent).await? {
                            return Ok(Outcome::NotIssued(Refusal::Expired));
                        }
                        commit_semantic_transaction(tx, deadline).await?;
                        Ok(Outcome::Committed(receipt))
                    })
                },
            )
            .await
            .finish_receipted_write()
            .await;
        match result {
            Ok(outcome) => outcome,
            Err(DurabilityError::CommitOutcomeUnknown) => Outcome::IssuedUnknown,
            Err(
                DurabilityError::CommitRejected
                | DurabilityError::CommitTransactionTimeout
                | DurabilityError::Database(crate::durability::SqlxFailureClass::RetryableStatement),
            ) => Outcome::NotIssued(Refusal::Busy),
            Err(_) => Outcome::ReadFailed,
        }
    }
}

async fn in_window(
    tx: &mut PgConnection,
    intent: &OutfitCorrectionIntent,
) -> Result<bool, DurabilityError> {
    Ok(sqlx::query_scalar(
        "SELECT floor(extract(epoch FROM clock_timestamp())*1000)::bigint BETWEEN $1 AND $2-1",
    )
    .bind(intent.issued_at_ms)
    .bind(intent.expires_at_ms)
    .fetch_one(tx)
    .await?)
}

async fn retained(
    tx: &mut Transaction<'_, Postgres>,
    intent: &OutfitCorrectionIntent,
    binding: &[u8; 32],
    authorization: &impl OutfitEffectAuthorization,
) -> Result<Option<OutfitCorrectionOutcome>, DurabilityError> {
    use OutfitCorrectionOutcome as Outcome;
    use OutfitCorrectionRefusal as Refusal;
    let row: Option<(Uuid, Vec<u8>, i64)> = sqlx::query_as(
        "SELECT snapshot_ref,intent_digest,projection_revision FROM game_admin_outfit_corrections
         WHERE issuer_id=$1 AND operation_id=$2",
    )
    .bind(&intent.issuer_id)
    .bind(intent.operation_id)
    .fetch_optional(&mut **tx)
    .await?;
    let Some((snapshot_ref, stored, projection_revision)) = row else {
        return Ok(None);
    };
    if !authorization
        .recheck(tx, intent, OutfitAuthorizationEffect::ReadReceipt)
        .await?
    {
        return Ok(Some(Outcome::NotIssued(Refusal::Forbidden)));
    }
    if stored != binding.as_slice() {
        return Ok(Some(Outcome::NotIssued(Refusal::IdempotencyConflict)));
    }
    let occurrence = AppearanceChangeOccurrence::from_bytes(*snapshot_ref.as_bytes())
        .map_err(|_| DurabilityError::InvalidStoredState)?;
    let native = load_appearance_receipt(tx, occurrence)
        .await?
        .ok_or(DurabilityError::InvalidStoredState)?;
    let native = decode_appearance_receipt(&native)?;
    if native.character_id != intent.character_id || native.after != intent.selection {
        return Err(DurabilityError::InvalidStoredState);
    }
    Ok(Some(Outcome::Committed(OutfitCorrectionReceipt {
        snapshot_ref,
        appearance_revision: native.committed_character_revision,
        character_revision: native.committed_character_revision,
        projection_revision: u64::try_from(projection_revision)
            .map_err(|_| DurabilityError::InvalidStoredState)?,
        display_look: native.after,
    })))
}

async fn stage(
    tx: &mut Transaction<'_, Postgres>,
    intent: &OutfitCorrectionIntent,
    fence: &CurrentCharacterGameplayFence,
    root: &super::super::character_progression::FencedCharacterRoot,
    validation: AppearanceValidationContext<impl AppearanceContent<String>>,
    binding: &[u8; 32],
) -> Result<Result<OutfitCorrectionReceipt, OutfitCorrectionRefusal>, DurabilityError> {
    use OutfitCorrectionRefusal as Refusal;
    let character = Uuid::from_bytes(*intent.character_id.as_bytes());
    let account = Uuid::from_bytes(*intent.account_id.as_bytes());
    let actual: Uuid =
        sqlx::query_scalar("SELECT account_id FROM game_character_roots WHERE character_id=$1")
            .bind(character)
            .fetch_one(&mut **tx)
            .await?;
    if actual != account {
        return Ok(Err(Refusal::TargetMismatch));
    }
    let state = sqlx::query(
        "SELECT character_revision::text,profile_revision,ruleset_revision,content_revision
         FROM game_character_progression_state WHERE character_id=$1 FOR UPDATE",
    )
    .bind(character)
    .fetch_optional(&mut **tx)
    .await?;
    let Some(state) = state else {
        return Ok(Err(Refusal::Busy));
    };
    if numeric_u64(&state, "character_revision")? != root.revision
        || !state_matches_root(&state, root)
    {
        return Err(DurabilityError::InvalidStoredState);
    }
    if intent.content_revision != root.content_revision
        || validation.content_revision != root.content_revision
    {
        return Ok(Err(Refusal::StaleRevision));
    }
    let pending: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM game_character_pending_respawns WHERE character_id=$1)",
    )
    .bind(character)
    .fetch_one(&mut **tx)
    .await?;
    if pending {
        return Ok(Err(Refusal::Busy));
    }
    let Some(before) = read_selected_appearance(tx, intent.character_id)
        .await
        .map_err(read_storage_error)?
    else {
        return Ok(Err(Refusal::NotReversible));
    };
    if before.committed_character_revision.get() > root.revision {
        return Err(DurabilityError::InvalidStoredState);
    }
    if before.committed_character_revision != intent.expected_appearance_revision {
        return Ok(Err(Refusal::StaleRevision));
    }
    let sex = item_action_sex(tx, intent.character_id).await?;
    if sex != validation.sex {
        return Ok(Err(Refusal::Busy));
    }
    lock_account_grants(tx, account).await?;
    let content = validation.content;
    let facts = earned_unlocks::read(tx, intent.character_id, &content.earned_grant_keys())
        .await
        .map_err(read_storage_error)?;
    if outfit_entitlement_revision(&facts)? != intent.expected_entitlement_revision {
        return Ok(Err(Refusal::StaleRevision));
    }
    let unlocks = EarnedCosmetics {
        content: &content,
        facts: &facts,
    }
    .with_sex(sex);
    if validate_selection(&before.selection, sex, &content, &unlocks).is_err() {
        return Ok(Err(Refusal::NotReversible));
    }
    if let Err(rejection) = validate_selection(&intent.selection, sex, &content, &unlocks) {
        return Ok(Err(match rejection {
            AppearanceRejection::UnknownOutfit => Refusal::OutfitUnknown,
            AppearanceRejection::UnknownMount
            | AppearanceRejection::AddonOutOfRange { .. }
            | AppearanceRejection::ColourOutOfPalette { .. } => Refusal::CombinationInvalid,
            AppearanceRejection::MountNotAuthorized
            | AppearanceRejection::OutfitNotAuthorized
            | AppearanceRejection::AddonNotAuthorized { .. } => Refusal::NotEntitled,
        }));
    }
    if !matches_reversal(tx, intent, character).await? {
        return Ok(Err(Refusal::NotReversible));
    }
    if before.selection == intent.selection {
        return Ok(Err(Refusal::CombinationInvalid));
    }
    let Some(fallback) = content.projection_fallback(sex) else {
        return Ok(Err(Refusal::Busy));
    };
    let snapshot_ref: Uuid = sqlx::query_scalar("SELECT uuidv7()")
        .fetch_one(&mut **tx)
        .await?;
    let occurrence = AppearanceChangeOccurrence::from_bytes(*snapshot_ref.as_bytes())
        .map_err(|_| DurabilityError::InvalidStoredState)?;
    let request = AppearanceChangeRequest {
        occurrence,
        before: Some(before),
        after: intent.selection.clone(),
        content_revision: intent.content_revision.clone(),
        transport_binding: None,
    };
    let next = store_selection(
        tx,
        intent.character_id,
        root.revision,
        &request,
        &appearance_binding(fence, &request, sex),
    )
    .await?;
    let shown = crate::domain::appearance::displayed_look(
        &request.after,
        &fallback,
        sex,
        &content,
        &unlocks,
    );
    super::super::public_projections::character_views::capture_displayed_look(
        tx,
        intent.character_id.as_bytes(),
        occurrence.as_bytes(),
        shown,
    )
    .await?;
    // Resolve the real owner projection revision, including coalescing with the
    // receipt, under the projection's existing deferred source triggers.
    sqlx::query("SET CONSTRAINTS public_v2_appearance, public_v2_appearance_proof IMMEDIATE")
        .execute(&mut **tx)
        .await?;
    let projection: i64 = sqlx::query_scalar(
        "SELECT revision FROM game_public_v2_heads
         WHERE family='character_outfit' AND world_id='' AND subject=$1::uuid::text
           AND payload->0->>'character_revision'=$2",
    )
    .bind(character)
    .bind(next.to_string())
    .fetch_one(&mut **tx)
    .await?;
    let revision = CharacterRevision::new(next).map_err(|_| DurabilityError::InvalidStoredState)?;
    sqlx::query(
        "INSERT INTO game_admin_outfit_corrections(issuer_id,operation_id,intent_digest,snapshot_ref,
            admin_id,account_id,world_id,reason_code,case_ref,evidence_ref,checked_entitlement_revision,projection_revision)
         VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12)",
    )
    .bind(&intent.issuer_id).bind(intent.operation_id).bind(binding.as_slice()).bind(snapshot_ref)
    .bind(&intent.admin_id).bind(account).bind(Uuid::from_bytes(*intent.world_id.as_bytes()))
    .bind(&intent.reason_code).bind(&intent.case_ref).bind(&intent.evidence_ref)
    .bind(&intent.expected_entitlement_revision).bind(projection).execute(&mut **tx).await?;
    Ok(Ok(OutfitCorrectionReceipt {
        snapshot_ref,
        appearance_revision: revision,
        character_revision: revision,
        projection_revision: u64::try_from(projection)
            .map_err(|_| DurabilityError::InvalidStoredState)?,
        display_look: request.after,
    }))
}

async fn matches_reversal(
    tx: &mut Transaction<'_, Postgres>,
    intent: &OutfitCorrectionIntent,
    character: Uuid,
) -> Result<bool, DurabilityError> {
    let Some(reference) = intent.evidence_ref.strip_prefix("appearance-snapshot:") else {
        return Ok(true);
    };
    let Ok(reference) = Uuid::parse_str(reference) else {
        return Ok(false);
    };
    let found: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM game_admin_outfit_corrections a
         JOIN game_character_appearance_receipts n ON n.appearance_occurrence_id=a.snapshot_ref
         WHERE a.issuer_id=$1 AND a.snapshot_ref=$2 AND a.account_id=$3 AND a.world_id=$4
           AND n.character_id=$5 AND n.committed_character_revision=$6::text::numeric
           AND n.outfit_before=$7 AND n.colours_before=$8 AND n.addons_before=$9
           AND n.mount_before IS NOT DISTINCT FROM $10)",
    )
    .bind(&intent.issuer_id)
    .bind(reference)
    .bind(Uuid::from_bytes(*intent.account_id.as_bytes()))
    .bind(Uuid::from_bytes(*intent.world_id.as_bytes()))
    .bind(character)
    .bind(intent.expected_appearance_revision.get().to_string())
    .bind(&intent.selection.outfit_key)
    .bind(intent.selection.colours.map(i32::from).to_vec())
    .bind(i16::from(intent.selection.addons))
    .bind(&intent.selection.mount_key)
    .fetch_one(&mut **tx)
    .await?;
    Ok(found)
}
