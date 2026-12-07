use super::{CutoverError, CutoverPlan};
use sqlx::{PgConnection, PgPool};
use std::num::NonZeroU64;
use tokio::time::{Instant, timeout_at};

/// Apply once to the separate control database using its provisioning role.
pub const CUTOVER_RECEIPT_SCHEMA: &str = include_str!("receipts.sql");

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CutoverBinding {
    operation_id: [u8; 16],
    intent_digest: [u8; 32],
    restore_event_id: [u8; 16],
    recovery_generation: NonZeroU64,
}

impl CutoverBinding {
    pub fn new(
        operation_id: [u8; 16],
        intent_digest: [u8; 32],
        restore_event_id: [u8; 16],
        recovery_generation: NonZeroU64,
    ) -> Result<Self, CutoverError> {
        let uuid_v7 = |id: &[u8; 16]| id[6] >> 4 == 7 && id[8] >> 6 == 2;
        if !uuid_v7(&operation_id) || !uuid_v7(&restore_event_id) {
            return Err(CutoverError::InvalidBinding);
        }
        Ok(Self {
            operation_id,
            intent_digest,
            restore_event_id,
            recovery_generation,
        })
    }
}

/// Physical cutover evidence. Platform acknowledgement comes from the separate
/// Restore Reconciliation path and is required for terminal ADM success.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CutoverReceipt {
    pub restore_event_id: [u8; 16],
    pub recovery_generation: NonZeroU64,
    pub previous_database_oid: i64,
    pub restored_database_oid: i64,
}

pub async fn lookup_cutover(
    control: &PgPool,
    operation_id: &[u8; 16],
    intent_digest: &[u8; 32],
    deadline: Instant,
) -> Result<Option<CutoverReceipt>, CutoverError> {
    if Instant::now() >= deadline {
        return Err(CutoverError::Expired);
    }
    timeout_at(deadline, async {
        let mut connection = control.acquire().await?;
        read_receipt(&mut connection, operation_id, intent_digest).await
    })
    .await
    .map_err(|_| CutoverError::Expired)?
}

pub(super) async fn lock_operation(
    connection: &mut PgConnection,
    binding: &CutoverBinding,
) -> Result<(), CutoverError> {
    let locked: bool = sqlx::query_scalar(
        "SELECT pg_try_advisory_xact_lock(hashtextextended('adm-db-cutover-operation:' || encode($1, 'hex'), 0))",
    )
    .bind(binding.operation_id.as_slice())
    .fetch_one(connection)
    .await?;
    if !locked {
        return Err(CutoverError::Busy);
    }
    Ok(())
}

pub(super) async fn read_bound_receipt(
    connection: &mut PgConnection,
    binding: &CutoverBinding,
) -> Result<Option<CutoverReceipt>, CutoverError> {
    read_receipt(connection, &binding.operation_id, &binding.intent_digest).await
}

type StoredReceipt = (Vec<u8>, Vec<u8>, String, i64, i64);

async fn read_receipt(
    connection: &mut PgConnection,
    operation_id: &[u8; 16],
    intent_digest: &[u8; 32],
) -> Result<Option<CutoverReceipt>, CutoverError> {
    let row: Option<StoredReceipt> = sqlx::query_as(
        "SELECT intent_digest, uuid_send(restore_event_id), recovery_generation::text,
                previous_database_oid, restored_database_oid
         FROM public.adm_game_cutover_receipts
         WHERE operation_id = encode($1, 'hex')::uuid",
    )
    .bind(operation_id.as_slice())
    .fetch_optional(connection)
    .await?;
    let Some((stored, event, generation, previous_database_oid, restored_database_oid)) = row
    else {
        return Ok(None);
    };
    if stored != *intent_digest {
        return Err(CutoverError::IdempotencyConflict);
    }
    Ok(Some(CutoverReceipt {
        restore_event_id: event.try_into().map_err(|_| CutoverError::InvalidBinding)?,
        recovery_generation: generation
            .parse()
            .map_err(|_| CutoverError::InvalidBinding)?,
        previous_database_oid,
        restored_database_oid,
    }))
}

pub(super) async fn record_receipt(
    connection: &mut PgConnection,
    binding: &CutoverBinding,
    plan: &CutoverPlan,
) -> Result<CutoverReceipt, CutoverError> {
    sqlx::query(
        "INSERT INTO public.adm_game_cutover_receipts
            (operation_id, intent_digest, restore_event_id, recovery_generation,
             previous_database_oid, restored_database_oid)
         VALUES (encode($1, 'hex')::uuid, $2, encode($3, 'hex')::uuid,
                 $4::text::numeric, $5, $6)",
    )
    .bind(binding.operation_id.as_slice())
    .bind(binding.intent_digest.as_slice())
    .bind(binding.restore_event_id.as_slice())
    .bind(binding.recovery_generation.to_string())
    .bind(plan.active_oid())
    .bind(plan.candidate_oid())
    .execute(connection)
    .await?;
    Ok(CutoverReceipt {
        restore_event_id: binding.restore_event_id,
        recovery_generation: binding.recovery_generation,
        previous_database_oid: plan.active_oid(),
        restored_database_oid: plan.candidate_oid(),
    })
}
