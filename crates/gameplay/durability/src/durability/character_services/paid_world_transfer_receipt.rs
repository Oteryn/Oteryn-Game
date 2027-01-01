use super::{Tx, lock_service_operation, operation_decided_by_another_profile, text, trusted_now};
use crate::character_recovery_fence::CharacterRecoveryFenceV1;
use crate::durability::{
    DurabilityError, DurabilityRoot,
    character_authority::{ReconciledCharacterAuthority, assert_recovery_fence},
    db::{begin_semantic_transaction, commit_semantic_read, commit_semantic_transaction},
    runtime_scope_assignment::{NodeIncarnationProof, prove_current_incarnation},
};
use crate::native_admission_source::{
    character_commands::{Input, Key, counter, source_authority_valid, uuid_v7},
    character_services_v2::{CharacterCommandIntentV2, PublishCharacterCommandReceiptV2},
    transfer_placement::{
        WORLD_TRANSFER_COMMAND, WorldTransferReceiptEvidence as Evidence,
        WorldTransferRecoveryEvidence,
    },
};
use serde_json::{Value, json};

impl DurabilityRoot {
    /// Verify immutable settlement evidence under the current Character Authority
    /// recovery and incarnation fences. Missing evidence leaves a listable intent
    /// unresolved unless recovery can durably close an already-expired intent.
    pub async fn reconcile_paid_world_transfer_receipt(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        proof: &NodeIncarnationProof,
        source: &str,
        key: &Key,
        input: Input<'_>,
        recover: bool,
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

        let (Ok(recovery), Ok(pass)) = (
            authority.record_for(self),
            self.issue_semantic_pass_in_turn().await,
        ) else {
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
                lock_service_operation(&mut tx, &key.operation_id).await?;
                let evidence =
                    reconcile(&mut tx, &source, &key, &raw, &intent, &recovery, recover).await?;
                match evidence {
                    Lookup::Found(evidence) => {
                        commit_semantic_read(tx, deadline).await?;
                        Ok(evidence)
                    }
                    Lookup::Missing if recover && recovery.predecessor_generation != 0 => {
                        let Some(rejection) =
                            close_expired(&mut tx, &source, &key, &raw, &intent, &recovery).await?
                        else {
                            return Ok(Evidence::IssuedUnknown);
                        };
                        Ok(match commit_semantic_transaction(tx, deadline).await {
                            Ok(()) => rejection,
                            Err(_) => Evidence::IssuedUnknown,
                        })
                    }
                    Lookup::Missing => Ok(Evidence::IssuedUnknown),
                }
            })
        })
        .await
        .unwrap_or(Evidence::ReadFailed)
    }
}

enum Lookup {
    Missing,
    Found(Evidence),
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
    recovery: &CharacterRecoveryFenceV1,
    recover: bool,
) -> Result<Lookup, DurabilityError> {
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
        return Ok(
            if operation_decided_by_another_profile(tx, &key.operation_id).await? {
                Lookup::Found(Evidence::Conflict)
            } else {
                Lookup::Missing
            },
        );
    };
    if stored.command != WORLD_TRANSFER_COMMAND
        || stored.intent != raw
        || stored.variant.as_deref() != intent.field("variant").and_then(Value::as_str)
        || stored.source_revision.as_deref().and_then(counter) != Some(key.source_revision)
    {
        return Ok(Lookup::Found(Evidence::Conflict));
    }
    let generation =
        counter(&stored.recovery_generation).ok_or(DurabilityError::InvalidStoredState)?;
    if stored.stopped
        || generation > recovery.recovery_generation
        || (generation < recovery.recovery_generation && !recover)
    {
        return Ok(Lookup::Found(Evidence::IssuedUnknown));
    }

    let receipt = PublishCharacterCommandReceiptV2::decode(&stored.receipt)
        .map_err(|_| DurabilityError::InvalidStoredState)?;
    if receipt.field("source_authority").and_then(Value::as_str) != Some(source) {
        return Ok(Lookup::Found(Evidence::Conflict));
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
        return Ok(Lookup::Found(retained_evidence(
            source, key, raw, recovery, generation, stored,
        )?));
    }

    if stored.moved {
        return Err(DurabilityError::InvalidStoredState);
    }
    let evidence = match stored.result_code.as_str() {
        "CHAR_CMD_INTENT_EXPIRED"
        | "CHAR_CMD_ACCOUNT_NOT_ELIGIBLE"
        | "CHAR_CMD_CHARACTER_NOT_FOUND"
        | "CHAR_CMD_OWNER_MISMATCH"
        | "CHAR_CMD_CHARACTER_IN_SESSION"
        | "CHAR_CMD_STALE_PRECONDITION"
        | "CHAR_CMD_LIFECYCLE_CONFLICT"
        | "CHAR_CMD_WORLD_NOT_ACCEPTED"
        | "CHAR_CMD_CHARACTER_NOT_TRANSFERABLE"
        | "CHAR_CMD_HOUSING_NOT_PREPARED" => {
            retained_evidence(source, key, raw, recovery, generation, stored)?
        }
        "CHAR_CMD_OPERATION_CONFLICT" => Evidence::Conflict,
        _ => Evidence::IssuedUnknown,
    };
    Ok(Lookup::Found(evidence))
}

fn retained_evidence(
    source: &str,
    key: &Key,
    raw: &[u8],
    recovery: &CharacterRecoveryFenceV1,
    generation: u64,
    stored: Stored,
) -> Result<Evidence, DurabilityError> {
    if generation < recovery.recovery_generation {
        let evidence = WorldTransferRecoveryEvidence::survived(
            source,
            &key.operation_id,
            recovery.recovery_generation,
            sqlx::types::Uuid::from_bytes(recovery.recovery_event_id).to_string(),
            raw,
            stored.receipt,
        )
        .map_err(|_| DurabilityError::InvalidStoredState)?;
        Ok(Evidence::Recovered(Box::new(evidence)))
    } else if stored.moved {
        Ok(Evidence::Committed(stored.receipt))
    } else {
        Ok(Evidence::Rejected {
            receipt: stored.receipt,
            result_code: stored.result_code,
        })
    }
}

/// Recovery can close a lost World move after its original execution window
/// ended. The caller still holds the same operation lock as the move writer.
async fn close_expired(
    tx: &mut Tx<'_>,
    source: &str,
    key: &Key,
    raw: &[u8],
    intent: &CharacterCommandIntentV2,
    recovery: &CharacterRecoveryFenceV1,
) -> Result<Option<Evidence>, DurabilityError> {
    let now = trusted_now(tx, Some(text(intent, "account_id")?)).await?;
    let now_unsigned = u64::try_from(now).map_err(|_| DurabilityError::InvalidStoredState)?;
    let expires = intent
        .field("expires_at_source")
        .and_then(decimal)
        .ok_or(DurabilityError::InvalidStoredState)?;
    if expires > now_unsigned.min(recovery.issued_at) {
        return Ok(None);
    }
    let moved: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM game_character_world_transfers WHERE operation_id=$1::text::uuid)",
    ).bind(&key.operation_id).fetch_one(&mut **tx).await?;
    if moved {
        return Err(DurabilityError::InvalidStoredState);
    }

    let result_code = "CHAR_CMD_INTENT_EXPIRED";
    let generation = recovery.recovery_generation.to_string();
    let receipt = PublishCharacterCommandReceiptV2::from_fields(
        [
            ("contract_version", json!(2)),
            ("operation", json!("PublishCharacterCommandReceiptV2")),
            ("source_authority", json!(source)),
            ("command", json!(WORLD_TRANSFER_COMMAND)),
            ("operation_id", json!(key.operation_id)),
            ("outcome", json!("REJECTED")),
            ("result_code", json!(result_code)),
            ("recovery_generation", json!(generation)),
            ("decided_at", json!(now.to_string())),
        ]
        .into_iter()
        .map(|(key, value)| (key.into(), value))
        .collect(),
    )
    .and_then(|receipt| receipt.encode())
    .map_err(|_| DurabilityError::InvalidStoredState)?;
    sqlx::query(
        "INSERT INTO game_character_service_receipts
         (operation_id, command, variant, source_revision, intent, receipt, result_code,
          recovery_generation, decided_at)
         VALUES($1::text::uuid, $2, $3, $4::text::numeric, $5, $6, $7, $8::text::numeric, $9)",
    )
    .bind(&key.operation_id)
    .bind(WORLD_TRANSFER_COMMAND)
    .bind(text(intent, "variant")?)
    .bind(key.source_revision.to_string())
    .bind(raw)
    .bind(&receipt)
    .bind(result_code)
    .bind(generation)
    .bind(now)
    .execute(&mut **tx)
    .await?;
    Ok(Some(Evidence::Rejected {
        receipt,
        result_code: result_code.into(),
    }))
}

fn decimal(value: &Value) -> Option<u64> {
    value.as_str().and_then(counter)
}
