use super::{CutoverError, CutoverPlan};
use oteryn_gameplay_native_admission_source::restore_notice::{RestoreNotice, encode};
use sqlx::{PgConnection, PgPool};
use std::num::NonZeroU64;
use tokio::time::{Instant, timeout_at};

/// Apply once to the separate control database using its provisioning role.
pub const CUTOVER_RECEIPT_SCHEMA: &str = include_str!("receipts.sql");

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CutoverBinding {
    operation_id: [u8; 16],
    intent_digest: [u8; 32],
    restore_event_id: [u8; 16],
    recovery_generation: NonZeroU64,
    restore_notice: String,
}

impl CutoverBinding {
    pub fn new(
        operation_id: [u8; 16],
        intent_digest: [u8; 32],
        notice: &RestoreNotice,
    ) -> Result<Self, CutoverError> {
        let uuid_v7 = |id: &[u8; 16]| id[6] >> 4 == 7 && id[8] >> 6 == 2;
        if !uuid_v7(&operation_id) {
            return Err(CutoverError::InvalidBinding);
        }
        Ok(Self {
            operation_id,
            intent_digest,
            restore_event_id: notice.restore_event_id,
            recovery_generation: NonZeroU64::new(notice.new_recovery_generation)
                .ok_or(CutoverError::InvalidBinding)?,
            restore_notice: encode(notice).map_err(|_| CutoverError::InvalidBinding)?,
        })
    }
}

/// Physical cutover evidence. Platform acknowledgement comes from the separate
/// Restore Reconciliation path and is required for terminal ADM success.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CutoverReceipt {
    pub restore_event_id: [u8; 16],
    pub recovery_generation: NonZeroU64,
    pub previous_database_oid: i64,
    pub restored_database_oid: i64,
    pub(super) restore_notice: String,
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
    let retained = read_receipt(connection, &binding.operation_id, &binding.intent_digest).await?;
    if retained.as_ref().is_some_and(|receipt| {
        receipt.restore_event_id != binding.restore_event_id
            || receipt.recovery_generation != binding.recovery_generation
            || receipt.restore_notice != binding.restore_notice
    }) {
        return Err(CutoverError::IdempotencyConflict);
    }
    Ok(retained)
}

type StoredReceipt = (Vec<u8>, Vec<u8>, String, i64, i64, String);

async fn read_receipt(
    connection: &mut PgConnection,
    operation_id: &[u8; 16],
    intent_digest: &[u8; 32],
) -> Result<Option<CutoverReceipt>, CutoverError> {
    let row: Option<StoredReceipt> = sqlx::query_as(
        "SELECT intent_digest, uuid_send(restore_event_id), recovery_generation::text,
                previous_database_oid, restored_database_oid, restore_notice
         FROM public.adm_game_cutover_receipts
         WHERE operation_id = encode($1, 'hex')::uuid",
    )
    .bind(operation_id.as_slice())
    .fetch_optional(connection)
    .await?;
    let Some((
        stored,
        event,
        generation,
        previous_database_oid,
        restored_database_oid,
        restore_notice,
    )) = row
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
        restore_notice,
    }))
}

pub(super) async fn record_receipt(
    connection: &mut PgConnection,
    binding: &CutoverBinding,
    plan: &CutoverPlan,
    effect_deadline: &str,
) -> Result<CutoverReceipt, CutoverError> {
    sqlx::query(
        "INSERT INTO public.adm_game_cutover_receipts
            (operation_id, intent_digest, restore_event_id, recovery_generation,
             previous_database_oid, restored_database_oid, restore_notice, effect_deadline)
         VALUES (encode($1, 'hex')::uuid, $2, encode($3, 'hex')::uuid,
                 $4::text::numeric, $5, $6, $7, $8::text::timestamptz)",
    )
    .bind(binding.operation_id.as_slice())
    .bind(binding.intent_digest.as_slice())
    .bind(binding.restore_event_id.as_slice())
    .bind(binding.recovery_generation.to_string())
    .bind(plan.active_oid())
    .bind(plan.candidate_oid())
    .bind(&binding.restore_notice)
    .bind(effect_deadline)
    .execute(connection)
    .await?;
    Ok(CutoverReceipt {
        restore_event_id: binding.restore_event_id,
        recovery_generation: binding.recovery_generation,
        previous_database_oid: plan.active_oid(),
        restored_database_oid: plan.candidate_oid(),
        restore_notice: binding.restore_notice.clone(),
    })
}
