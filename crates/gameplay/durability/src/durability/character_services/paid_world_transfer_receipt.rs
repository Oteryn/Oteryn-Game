use super::{Tx, lock_service_operation, operation_decided_by_another_profile};
use crate::durability::{
    DurabilityError, DurabilityRoot,
    character_authority::{ReconciledCharacterAuthority, assert_recovery_fence},
    db::{begin_semantic_transaction, commit_semantic_read},
    runtime_scope_assignment::{NodeIncarnationProof, prove_current_incarnation},
};
use crate::native_admission_source::{
    character_commands::{Input, Key, counter, source_authority_valid, uuid_v7},
    character_services_v2::{CharacterCommandIntentV2, PublishCharacterCommandReceiptV2},
    transfer_placement::{WORLD_TRANSFER_COMMAND, WorldTransferReceiptEvidence as Evidence},
};
use serde_json::Value;

impl DurabilityRoot {
    /// Verify immutable settlement evidence under the current Character Authority
    /// recovery and incarnation fences. Missing evidence leaves a listable intent
    /// unresolved. This entry cannot create a move or a no-effect receipt.
    pub async fn reconcile_paid_world_transfer_receipt(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        proof: &NodeIncarnationProof,
        source: &str,
        key: &Key,
        input: Input<'_>,
    ) -> Evidence {
        if !source_authority_valid(source) || !uuid_v7(&key.operation_id) {
            return Evidence::NotIssued;
        }
        let raw = match input {
            Input::Intent(raw) => raw,
            Input::ReadConflict => return Evidence::Conflict,
            Input::Oversized | Input::Unsupported => return Evidence::NotIssued,
        };
        let Ok(intent) = CharacterCommandIntentV2::decode(raw) else {
            return Evidence::NotIssued;
        };
        if intent.field("command").and_then(Value::as_str) != Some(WORLD_TRANSFER_COMMAND)
            || intent.field("operation_id").and_then(Value::as_str) != Some(&key.operation_id)
            || intent.field("source_revision").and_then(decimal) != Some(key.source_revision)
        {
            return Evidence::Conflict;
        }

        let (Ok(recovery), Ok(pass)) = (authority.record_for(self), self.try_issue_semantic_pass())
        else {
            return Evidence::ReadFailed;
        };
        let proof = proof.clone();
        let key = key.clone();
        let raw = raw.to_vec();
        let source = source.to_owned();
        pass.run(move |holder, deadline| {
            Box::pin(async move {
                let mut tx = begin_semantic_transaction(holder, deadline).await?;
                assert_recovery_fence(&mut tx, &recovery).await?;
                if !prove_current_incarnation(&mut tx, &proof).await? {
                    return Err(DurabilityError::Unavailable);
                }
                let evidence = reconcile(
                    &mut tx,
                    &source,
                    &key,
                    &raw,
                    &intent,
                    recovery.recovery_generation,
                )
                .await?;
                commit_semantic_read(tx, deadline).await?;
                Ok(evidence)
            })
        })
        .await
        .unwrap_or(Evidence::ReadFailed)
    }
}

#[derive(sqlx::FromRow)]
struct Stored {
    command: String,
    variant: Option<String>,
    intent: Vec<u8>,
    source_revision: Option<String>,
    receipt: Vec<u8>,
    result_code: String,
    recovery_generation: String,
    decided_at: i64,
    stopped: bool,
    moved: bool,
}

async fn reconcile(
    tx: &mut Tx<'_>,
    source: &str,
    key: &Key,
    raw: &[u8],
    intent: &CharacterCommandIntentV2,
    generation: u64,
) -> Result<Evidence, DurabilityError> {
    lock_service_operation(tx, &key.operation_id).await?;
    let stored: Option<Stored> = sqlx::query_as(
        "SELECT d.command, d.variant, d.intent, d.source_revision::text, d.receipt, d.result_code,
                d.recovery_generation::text, d.decided_at,
                EXISTS(SELECT 1 FROM game_character_service_receipt_stops s
                       WHERE s.operation_id = d.operation_id) AS stopped,
                EXISTS(SELECT 1 FROM game_character_world_transfers m
                       WHERE m.operation_id = d.operation_id) AS moved
         FROM game_character_service_receipts d
         WHERE d.operation_id = $1::text::uuid",
    )
    .bind(&key.operation_id)
    .fetch_optional(&mut **tx)
    .await?;
    let Some(stored) = stored else {
        return Ok(if operation_decided_by_another_profile(tx, &key.operation_id).await? {
            Evidence::Conflict
        } else {
            Evidence::IssuedUnknown
        });
    };
    if stored.command != WORLD_TRANSFER_COMMAND
        || stored.intent != raw
        || stored.variant.as_deref() != intent.field("variant").and_then(Value::as_str)
        || stored.source_revision.as_deref().and_then(counter) != Some(key.source_revision)
    {
        return Ok(Evidence::Conflict);
    }
    if stored.stopped || counter(&stored.recovery_generation) != Some(generation) {
        return Ok(Evidence::IssuedUnknown);
    }

    let receipt = PublishCharacterCommandReceiptV2::decode(&stored.receipt)
        .map_err(|_| DurabilityError::InvalidStoredState)?;
    if receipt.field("source_authority").and_then(Value::as_str) != Some(source) {
        return Ok(Evidence::Conflict);
    }
    if receipt.field("operation_id") != intent.field("operation_id")
        || receipt.field("command") != intent.field("command")
        || receipt.field("result_code").and_then(Value::as_str) != Some(&stored.result_code)
        || receipt.field("recovery_generation").and_then(decimal) != Some(generation)
        || receipt.field("decided_at").and_then(decimal) != u64::try_from(stored.decided_at).ok()
    {
        return Err(DurabilityError::InvalidStoredState);
    }

    if stored.result_code == "CHAR_CMD_OK" {
        let revision = intent
            .field("expected_character_revision")
            .and_then(decimal)
            .and_then(|revision| revision.checked_add(1))
            .ok_or(DurabilityError::InvalidStoredState)?;
        if !stored.moved
            || receipt.field("character_id") != intent.field("character_id")
            || receipt.field("account_id") != intent.field("account_id")
            || receipt.field("from_world_id") != intent.field("expected_from_world_id")
            || receipt.field("world_id") != intent.field("target_world_id")
            || receipt.field("character_revision").and_then(decimal) != Some(revision)
        {
            return Err(DurabilityError::InvalidStoredState);
        }
        return Ok(Evidence::Committed(stored.receipt));
    }

    if stored.moved {
        return Err(DurabilityError::InvalidStoredState);
    }
    match stored.result_code.as_str() {
        "CHAR_CMD_INTENT_EXPIRED"
        | "CHAR_CMD_ACCOUNT_NOT_ELIGIBLE"
        | "CHAR_CMD_CHARACTER_NOT_FOUND"
        | "CHAR_CMD_OWNER_MISMATCH"
        | "CHAR_CMD_CHARACTER_IN_SESSION"
        | "CHAR_CMD_STALE_PRECONDITION"
        | "CHAR_CMD_LIFECYCLE_CONFLICT"
        | "CHAR_CMD_WORLD_NOT_ACCEPTED"
        | "CHAR_CMD_CHARACTER_NOT_TRANSFERABLE"
        | "CHAR_CMD_HOUSING_NOT_PREPARED" => Ok(Evidence::Rejected {
            receipt: stored.receipt,
            result_code: stored.result_code,
        }),
        "CHAR_CMD_OPERATION_CONFLICT" => Ok(Evidence::Conflict),
        _ => Ok(Evidence::IssuedUnknown),
    }
}

fn decimal(value: &Value) -> Option<u64> {
    value.as_str().and_then(counter)
}
