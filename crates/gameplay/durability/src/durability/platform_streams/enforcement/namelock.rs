//! Login and Character Services use the stream that the ADM decision writes and the locks that
//! Platform's name lock stream brings (migration 5305); a rename ends both.
use super::{
    DurabilityError, DurabilityRoot, ReconciledCharacterAuthority, Tx, assert_recovery_fence,
    begin_semantic_transaction,
};
use crate::domain::CharacterId;
use crate::durability::db::commit_semantic_read;

impl DurabilityRoot {
    pub async fn character_namelocked(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        character: CharacterId,
    ) -> Result<bool, DurabilityError> {
        let recovery = authority
            .record_for(self)
            .map_err(|_| DurabilityError::InvalidStoredState)?;
        self.issue_semantic_pass_in_turn()
            .await?
            .run(move |holder, deadline| {
                Box::pin(async move {
                    let mut tx = begin_semantic_transaction(holder, deadline).await?;
                    assert_recovery_fence(&mut tx, &recovery).await?;
                    let locked = is_active(&mut tx, character.as_bytes()).await?;
                    commit_semantic_read(tx, deadline).await?;
                    Ok(locked)
                })
            })
            .await
    }
}

pub(in crate::durability) async fn is_active(
    tx: &mut Tx<'_>,
    character: &[u8; 16],
) -> Result<bool, DurabilityError> {
    Ok(
        sqlx::query_scalar("SELECT game_enforcement_namelocked(encode($1,'hex')::uuid)")
            .bind(character.as_slice())
            .fetch_one(&mut **tx)
            .await?,
    )
}

/// The rename owner holds the admission and portfolio locks. Its receipt,
/// each lift receipt and the name change commit in the same transaction.
pub(in crate::durability) async fn lift_after_rename(
    tx: &mut Tx<'_>,
    character: &str,
    rename_operation: &str,
) -> Result<(), DurabilityError> {
    lift(tx, character, Some(rename_operation), None).await
}

/// The Store delivery `store_operation` renamed the Character. Its delivery row
/// follows in the same transaction.
pub(in crate::durability) async fn lift_after_store_rename(
    tx: &mut Tx<'_>,
    character: &str,
    store_operation: &str,
) -> Result<(), DurabilityError> {
    lift(tx, character, None, Some(store_operation)).await
}

async fn lift(
    tx: &mut Tx<'_>,
    character: &str,
    rename_operation: Option<&str>,
    store_operation: Option<&str>,
) -> Result<(), DurabilityError> {
    sqlx::query(
        "WITH lifted AS (
             UPDATE game_platform_enforcement_streams SET state='REVOKED'
             WHERE character_id=$1::uuid AND profile='NAMELOCK' AND state='ACTIVE'
             RETURNING sanction_stream_id, decision_revision
         )
         INSERT INTO game_enforcement_namelock_rename_receipts
             (sanction_stream_id, decision_revision, rename_operation_id, store_operation_id)
         SELECT sanction_stream_id, decision_revision, $2::uuid, $3::uuid FROM lifted",
    )
    .bind(character)
    .bind(rename_operation)
    .bind(store_operation)
    .execute(&mut **tx)
    .await?;
    sqlx::query(
        "UPDATE game_platform_name_locks SET rename_operation_id=$2::uuid,
             store_operation_id=$3::uuid
         WHERE character_id=$1::uuid AND active
           AND rename_operation_id IS NULL AND store_operation_id IS NULL",
    )
    .bind(character)
    .bind(rename_operation)
    .bind(store_operation)
    .execute(&mut **tx)
    .await?;
    Ok(())
}
