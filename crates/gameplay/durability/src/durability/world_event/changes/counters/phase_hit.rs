//! A qualified attacker spends personal credit once per active phase.
use super::*;
use crate::durability::character_progression::{
    CurrentCharacterGameplayFence, assert_gameplay_fence,
};

impl DurabilityRoot {
    pub async fn apply_phase_hit(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterGameplayFence,
        epoch: u64,
        kind: CounterKind,
    ) -> Result<bool, DurabilityError> {
        let Some(gate) = PERSONAL_PHASE_GATES.into_iter().find(|g| g.kind == kind) else {
            return Ok(false);
        };
        let recovery = authority
            .record_for(self)
            .map_err(|_| DurabilityError::Unavailable)?;
        let node = node.clone();
        let scope = fence.runtime_scope;
        let world = scope.world_id();
        self.issue_semantic_pass_in_turn()
            .await?
            .run(move |holder, deadline| {
                Box::pin(async move {
                    let mut tx = begin_semantic_transaction(holder, deadline).await?;
                    let Some(current) = authorize(
                        &mut tx,
                        &recovery,
                        &node,
                        scope,
                        fence.scope_ownership_generation,
                        epoch,
                    )
                    .await?
                    else {
                        return Ok(false);
                    };
                    if assert_gameplay_fence(&mut tx, &fence, &node)
                        .await?
                        .is_err()
                    {
                        return Ok(false);
                    }
                    let state = states(&mut tx, world, true).await?[kind.index()];
                    if state.epoch != epoch
                        || state.stage != gate.stage
                        || !current.current(&mut tx).await?
                    {
                        return Ok(false);
                    }
                    let result = sqlx::query(
                        "UPDATE game_world_change_personal_counters
                    SET counter=0, qualified_phase=$4::text::numeric
                    WHERE world_id=encode($1,'hex')::uuid AND change_key=$2
                      AND character_id=encode($3,'hex')::uuid AND counter >= $5::text::numeric
                      AND qualified_phase IS DISTINCT FROM $4::text::numeric",
                    )
                    .bind(world.as_bytes().as_slice())
                    .bind(kind.key())
                    .bind(fence.character_id.as_bytes().as_slice())
                    .bind(state.phase_version.to_string())
                    .bind(gate.minimum.to_string())
                    .execute(&mut *tx)
                    .await?;
                    commit_semantic_transaction(tx, deadline).await?;
                    Ok(result.rows_affected() == 1)
                })
            })
            .await
    }
}
