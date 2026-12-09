use super::{GameSessionId, Result};
use sqlx::{Postgres, Transaction};

/// Stage the locator from the session row protected by the caller's fences.
pub(super) async fn stage(
    tx: &mut Transaction<'_, Postgres>,
    session: GameSessionId,
    present: bool,
) -> Result<()> {
    sqlx::query("SELECT game_stage_recovery_locator(encode($1,'hex')::uuid, $2)")
        .bind(session.as_bytes().as_slice())
        .bind(present)
        .execute(&mut **tx)
        .await?;
    Ok(())
}

use super::super::{
    DurabilityError, DurabilityRoot, db,
    runtime_scope_assignment::{NodeRegistrationFact, RuntimeScopeAssignment},
};
use super::RuntimeScopeRefV1;

impl DurabilityRoot {
    /// Preserve the node's reporting inputs for this Channel assignment, also
    /// when transport is disabled or the offline executor releases the session.
    pub async fn bind_recovery_locator_assignment(
        &self,
        current: &RuntimeScopeAssignment,
        node: NodeRegistrationFact,
        epoch: i64,
        source: String,
    ) -> Result<()> {
        let RuntimeScopeRefV1::Channel {
            world_id,
            channel_id,
        } = current.scope
        else {
            return Err(DurabilityError::InvalidStoredState);
        };
        let generation = i64::try_from(current.ownership_generation)
            .map_err(|_| DurabilityError::InvalidStoredState)?;
        self.try_issue_semantic_pass()?.run(move |holder, deadline| Box::pin(async move {
            let mut tx = db::begin_semantic_transaction(holder, deadline).await?;
            let bound = sqlx::query(
                "INSERT INTO game_recovery_locator_assignments
                    (world_id, channel_id, scope_ownership_generation, assignment_epoch, source_authority)
                 SELECT world_id, channel_id, $3, $4, $5 FROM game_runtime_scope_assignments
                 WHERE scope_key=decode('01','hex') || $1 || $2
                   AND ownership_generation=$3::bigint AND state=1
                   AND holder_node_id=encode($6,'hex')::uuid AND holder_registration_revision=$7::text::numeric
                 FOR SHARE
                 ON CONFLICT (world_id, channel_id, scope_ownership_generation) DO UPDATE
                    SET assignment_epoch=EXCLUDED.assignment_epoch, source_authority=EXCLUDED.source_authority
                 WHERE game_recovery_locator_assignments.assignment_epoch < EXCLUDED.assignment_epoch
                    OR (game_recovery_locator_assignments.assignment_epoch = EXCLUDED.assignment_epoch
                        AND game_recovery_locator_assignments.source_authority = EXCLUDED.source_authority)",
            )
            .bind(world_id.as_bytes().as_slice())
            .bind(channel_id.as_bytes().as_slice())
            .bind(generation)
            .bind(epoch)
            .bind(source)
            .bind(node.node_id().as_bytes().as_slice())
            .bind(node.registration_revision().to_string())
            .execute(&mut *tx)
            .await?;
            if bound.rows_affected() != 1 {
                return Err(DurabilityError::Unavailable);
            }
            db::commit_semantic_transaction(tx, deadline).await
        })).await
    }
}
