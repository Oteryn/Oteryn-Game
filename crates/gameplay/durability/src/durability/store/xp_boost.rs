//! Server-save prices are checked again under the character lock before Platform debit.
use super::super::{
    DurabilityRoot,
    character_authority::{ReconciledCharacterAuthority, assert_recovery_fence},
    character_progression::CurrentCharacterGameplayFence,
    db::{begin_semantic_transaction, commit_semantic_read, commit_semantic_transaction, lock_admission_relations},
    runtime_scope_assignment::NodeIncarnationProof,
};
use super::{PurchaseRequest, PurchaseRequestState, StoreDurabilityError};
use super::storage::assert_store_fence;

impl DurabilityRoot {
    pub async fn next_store_xp_boost_tier(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterGameplayFence,
        origin_channel: [u8; 16],
    ) -> Result<Option<i16>, StoreDurabilityError> {
        let recovery = authority
            .record_for(self)
            .map_err(|_| StoreDurabilityError::AuthorityRejected)?;
        let node = node.clone();
        self.try_issue_semantic_pass()?.run(move |holder, deadline| Box::pin(async move {
            let mut tx = begin_semantic_transaction(holder, deadline).await?;
            assert_recovery_fence(&mut tx, &recovery).await?;
            lock_admission_relations(&mut tx).await?;
            if !assert_store_fence(&mut tx, &fence, &node, Some(origin_channel)).await? {
                return Ok(Err(StoreDurabilityError::AuthorityRejected));
            }
            let tier = sqlx::query_scalar("SELECT tier FROM game_store_xp_boost_tier(encode($1,'hex')::uuid,encode($2,'hex')::uuid) WHERE tier <= 5")
                .bind(fence.character_id.as_bytes().as_slice())
                .bind(fence.runtime_scope.world_id().as_bytes().as_slice())
                .fetch_optional(&mut *tx).await?;
            commit_semantic_read(tx, deadline).await?;
            Ok(Ok(tier))
        })).await?
    }

    pub async fn reserve_store_xp_boost(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterGameplayFence,
        request: PurchaseRequest,
        tier: i16,
    ) -> Result<bool, StoreDurabilityError> {
        request.validate()?;
        let recovery = authority.record_for(self)
            .map_err(|_| StoreDurabilityError::AuthorityRejected)?;
        let node = node.clone();
        self.try_issue_semantic_pass()?.run(move |holder, deadline| Box::pin(async move {
            let mut tx = begin_semantic_transaction(holder, deadline).await?;
            assert_recovery_fence(&mut tx, &recovery).await?;
            lock_admission_relations(&mut tx).await?;
            super::purchase::lock_request(&mut tx, &request).await?;
            if !super::purchase::assert_character_purchase_fence(&mut tx, &node, &fence, &request).await? {
                return Ok(Err(StoreDurabilityError::AuthorityRejected));
            }
            match super::purchase::read_request(&mut tx, &request).await {
                Ok(Some(PurchaseRequestState::Sent)) => {}
                Err(error) => return Ok(Err(error)),
                _ => return Ok(Err(StoreDurabilityError::ConflictingBinding)),
            }
            sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended('oteryn:xp-boost:'||encode($1,'hex'),0))")
                .bind(request.character_id.as_slice()).execute(&mut *tx).await?;
            let world = fence.runtime_scope.world_id();
            let allowed: bool = sqlx::query_scalar(
                "WITH reserved AS (
                    INSERT INTO game_store_xp_checkouts(purchase_id,character_id,world_id,reset_epoch,tier)
                    SELECT encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,epoch,tier
                    FROM game_store_xp_boost_tier(encode($2,'hex')::uuid,encode($3,'hex')::uuid)
                    WHERE tier=$4 AND tier BETWEEN 1 AND 5 RETURNING purchase_id
                 ) SELECT EXISTS(SELECT FROM reserved) OR EXISTS(
                    SELECT FROM game_store_xp_checkouts WHERE purchase_id=encode($1,'hex')::uuid
                    AND character_id=encode($2,'hex')::uuid AND world_id=encode($3,'hex')::uuid
                    AND tier=$4 AND operation_id IS NULL)"
            ).bind(request.purchase_request_id.as_slice()).bind(request.character_id.as_slice())
                .bind(world.as_bytes().as_slice()).bind(tier).fetch_one(&mut *tx).await?;
            commit_semantic_transaction(tx, deadline).await?;
            Ok(Ok(allowed))
        })).await?
    }
}
