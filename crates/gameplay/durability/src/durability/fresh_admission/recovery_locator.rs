use super::{GameSessionId, Result};
use sqlx::{PgPool, Postgres, Transaction};

/// Stage the locator from the session row protected by the caller's fences.
pub(in crate::durability) async fn stage(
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
    DurabilityError, DurabilityRoot,
    runtime_scope_assignment::{NodeRegistrationFact, RuntimeScopeAssignment},
};
use super::RuntimeScopeRefV1;

impl DurabilityRoot {
    /// Bind the reporter's Platform identity under the current Channel assignment.
    /// This uses the reporter's pool, independently of admission durability.
    pub async fn bind_recovery_locator_assignment(
        pool: &PgPool,
        current: &RuntimeScopeAssignment,
        node: NodeRegistrationFact,
        epoch: i64,
        source: &str,
    ) -> Result<()> {
        let RuntimeScopeRefV1::Channel {
            world_id,
            channel_id,
        } = current.scope
        else {
            return Err(DurabilityError::InvalidStoredState);
        };
        let generation = current.ownership_generation.to_string();
        let bound = sqlx::query(
            "WITH holder AS MATERIALIZED (
                 SELECT world_id, channel_id, holder_node_id, holder_registration_revision
                 FROM game_runtime_scope_assignments
                 WHERE scope_key=decode('01','hex') || $1 || $2
                   AND ownership_generation=$3::text::numeric AND state=1
                   AND holder_node_id=encode($6,'hex')::uuid AND holder_registration_revision=$7::text::numeric
                 FOR SHARE
             )
             INSERT INTO game_recovery_locator_assignments
                (world_id, channel_id, scope_ownership_generation, assignment_epoch, source_authority)
             SELECT world_id, channel_id, $3::text::numeric, $4, $5 FROM holder
             WHERE game_node_lock_current_registration(holder_node_id, holder_registration_revision)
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
        .execute(pool)
        .await?;
        if bound.rows_affected() != 1 {
            return Err(DurabilityError::Unavailable);
        }
        Ok(())
    }
}
