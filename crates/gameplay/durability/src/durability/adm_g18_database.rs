use super::{
    DurabilityError, DurabilityRoot,
    character_authority::{
        CharacterAuthorityError, ReconciledCharacterAuthority, assert_recovery_fence,
    },
    db::{begin_semantic_transaction, commit_semantic_read},
};
use crate::adm_g18_cutover::CutoverReceipt;

impl DurabilityRoot {
    pub(crate) async fn verify_cutover_authority(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        receipt: &CutoverReceipt,
    ) -> Result<(), CharacterAuthorityError> {
        let current = authority.record_for(self)?;
        if current.recovery_event_id != receipt.restore_event_id
            || current.recovery_generation != receipt.recovery_generation.get()
        {
            return Err(CharacterAuthorityError::Conflict);
        }
        let expected_oid = receipt.restored_database_oid;
        self.try_issue_semantic_pass()?
            .run(move |holder, deadline| {
                Box::pin(async move {
                    let mut tx = begin_semantic_transaction(holder, deadline).await?;
                    assert_recovery_fence(&mut tx, &current).await?;
                    let oid: i64 = sqlx::query_scalar(
                        "SELECT oid::bigint FROM pg_catalog.pg_database
                         WHERE datname = pg_catalog.current_database()",
                    )
                    .fetch_one(&mut *tx)
                    .await
                    .map_err(DurabilityError::from)?;
                    if oid != expected_oid {
                        return Ok(Err(CharacterAuthorityError::Conflict));
                    }
                    commit_semantic_read(tx, deadline).await?;
                    Ok(Ok(()))
                })
            })
            .await?
    }
}
