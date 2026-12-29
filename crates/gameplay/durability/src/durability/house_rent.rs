//! Bounded periodic house-rent worker.
use super::character_authority::{ReconciledCharacterAuthority, assert_recovery_fence};
use super::db::{begin_semantic_transaction, commit_semantic_transaction};
use super::runtime_scope_assignment::NodeIncarnationProof;
use super::{DurabilityError, DurabilityRoot};
use crate::foundation::{RuntimeScopeRefV1, ScopeOwnershipGeneration};

impl DurabilityRoot {
    pub async fn advance_house_rent(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        scope: RuntimeScopeRefV1,
        generation: u64,
    ) -> Result<bool, DurabilityError> {
        let RuntimeScopeRefV1::Channel { world_id, .. } = scope else {
            return Err(DurabilityError::Unavailable);
        };
        let ownership =
            ScopeOwnershipGeneration::new(generation).map_err(|_| DurabilityError::Unavailable)?;
        let recovery = authority
            .record_for(self)
            .map_err(|_| DurabilityError::Unavailable)?;
        let node = node.clone();
        self.issue_semantic_pass_in_turn().await?
            .run(move |holder, deadline| {
                Box::pin(async move {
                    let mut tx = begin_semantic_transaction(holder, deadline).await?;
                    assert_recovery_fence(&mut tx, &recovery).await?;
                    super::db::lock_admission_relations(&mut tx).await?;
                    if !super::character_progression::assert_runtime_scope_fence(
                        &mut tx, scope, ownership, &node,
                    ).await? {
                        return Err(DurabilityError::Unavailable);
                    }
                    let retired: Option<String> = sqlx::query_scalar(
                        "SELECT game_house_sale_retire_due(encode($1,'hex')::uuid,encode($2,'hex')::uuid,$3::text::numeric,$4)",
                    )
                    .bind(world_id.as_bytes().as_slice())
                    .bind(node.fact().node_id().as_bytes().as_slice())
                    .bind(node.fact().registration_revision().to_string())
                    .bind(node.sql_possession_secret())
                    .fetch_one(&mut *tx)
                    .await?;
                    if let Some(event) = retired {
                        let p = super::house_disposition::scope_payload(scope, generation)
                            .map_err(|_| DurabilityError::Unavailable)?;
                        super::house_sale::audit::write(&mut tx, &node, &p, &event).await?;
                        commit_semantic_transaction(tx, deadline).await?;
                        return Ok(true);
                    }
                    let (changed, operation, cancelled_operation): (bool, Option<String>, Option<String>) = sqlx::query_as(
                        "SELECT r.changed,r.operation,to_jsonb(r)->>'cancelled_operation' FROM game_house_rent_tick(encode($1,'hex')::uuid,encode($2,'hex')::uuid,$3::text::numeric,$4) r",
                    )
                    .bind(world_id.as_bytes().as_slice())
                    .bind(node.fact().node_id().as_bytes().as_slice())
                    .bind(node.fact().registration_revision().to_string())
                    .bind(node.sql_possession_secret())
                    .fetch_one(&mut *tx)
                    .await?;
                    for operation in [cancelled_operation, operation].iter().flatten() {
                        super::house_disposition::write_disposition_audit(
                            &mut tx, &node, scope, generation, operation,
                        ).await?;
                    }
                    commit_semantic_transaction(tx, deadline).await?;
                    Ok(changed)
                })
            })
            .await
    }
}
