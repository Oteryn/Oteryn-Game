use super::*;
use crate::foundation::RuntimeScopeRefV1;
use std::time::Duration;

pub struct CorpseTransformCommit {
    pub item: String,
    pub definition: String,
    pub lateness_ms: i64,
}

impl DurabilityRoot {
    /// Read the next durable deadline for this exact scope. This is a wake-up
    /// hint only; the writer proves the owner, custody and deadline again.
    pub async fn next_corpse_transform(
        &self,
        recovery: &ReconciledCharacterAuthority<'_, '_>,
        scope: RuntimeScopeRefV1,
        generation: u64,
    ) -> Result<Option<Duration>> {
        let record = recovery
            .record_for(self)
            .map_err(|_| SpellItemError::Rejected("corpse timer recovery authority"))?;
        let millis = self.try_issue_semantic_pass()?.run(move |holder, deadline| {
            Box::pin(async move {
                let mut tx = begin_spell_owner_transaction(holder, deadline).await?;
                assert_recovery_fence(&mut tx, &record).await?;
                let millis: Option<i64> = sqlx::query_scalar(
                    "SELECT min(p.expires_at_unix_ms)
                            - floor(extract(epoch FROM statement_timestamp())*1000)::bigint
                       FROM game_item_ground_locations g
                       JOIN game_item_mint_receipts m USING (item_instance_id)
                       JOIN game_item_instances i USING (item_instance_id)
                       JOIN game_spell_field_temporal_schedules p
                         ON p.item_instance_id=g.item_instance_id
                        AND p.source_transaction_id=m.transaction_id
                      WHERE g.world_id=encode($1,'hex')::uuid AND i.world_id=g.world_id
                        AND g.scope_kind=$4
                        AND g.channel_id IS NOT DISTINCT FROM encode($2,'hex')::uuid
                        AND g.instance_id IS NOT DISTINCT FROM encode($3,'hex')::uuid
                        AND m.loot_purpose_key='CORPSE_MATERIALIZATION' AND m.draw_ordinal=0
                        AND CASE WHEN g.scope_kind=1 THEN
                            g.runtime_scope_ownership_generation=$5::text::numeric
                            OR game_corpse_stage_ground_current(g.item_instance_id,g.world_id,g.channel_id,$5::text::numeric,g.stack_ordinal)
                          ELSE game_instance_corpse_stage_current(g.item_instance_id,g.world_id,g.instance_id,$5::text::numeric,g.stack_ordinal)
                        END
                        AND i.lifecycle=1 AND i.quantity=1
                        AND (i.definition_family,i.definition_production_key,i.definition_revision_ref)
                          = (p.definition_family,p.definition_production_key,p.definition_revision)
                        AND NOT EXISTS (
                            SELECT 1 FROM game_spell_field_temporal_receipts r
                             WHERE r.item_instance_id=p.item_instance_id AND r.source_stage=p.source_stage
                        )",
                )
                .bind(scope.world_id().as_bytes().as_slice())
                .bind(scope.channel_id().map(|id| id.as_bytes().to_vec()))
                .bind(scope.instance_id().map(|id| id.to_vec()))
                .bind(if scope.instance_id().is_some() { 2_i16 } else { 1_i16 })
                .bind(generation.to_string())
                .fetch_one(&mut *tx)
                .await?;
                super::super::db::commit_semantic_read(tx, deadline).await?;
                Ok(millis)
            })
        }).await?;
        Ok(millis.map(|ms| Duration::from_millis(u64::try_from(ms.max(0)).unwrap_or(0))))
    }

    /// Commit one due corpse stage under the same runtime, lane, recovery,
    /// and SQL custody fences as the existing timed Item pass.
    pub async fn commit_due_corpse_transform(
        &self,
        permit: &SpellLanePermit,
        recovery: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        scope: RuntimeScopeRefV1,
        generation: u64,
    ) -> Result<Option<CorpseTransformCommit>> {
        let record = recovery
            .record_for(self)
            .map_err(|_| SpellItemError::Rejected("corpse timer recovery authority"))?;
        let node = node.clone();
        let mut context = permit;
        self.try_issue_semantic_pass()?
            .run_with_context(&mut context, move |holder, deadline, permit| {
                Box::pin(async move {
                    let mut tx = begin_spell_owner_transaction(holder, deadline).await?;
                    let result = async {
                        let authority = assert_spell_item_scope_with_recovery(
                            &mut tx, permit, &record, &node, scope, generation,
                        ).await?;
                        drain_selected_field_chains(&mut tx, &authority, 1, FieldChainSelection::Corpse)
                            .await.map(|result| result.corpse)
                    }.await;
                    let stage = match result {
                        Ok(stage) => stage,
                        Err(error) => return Ok(Err(error)),
                    };
                    super::super::db::commit_semantic_transaction(tx, deadline).await?;
                    Ok(Ok(stage.map(|stage| {
                        let elapsed_ms = i64::try_from(stage.observed_at.elapsed().as_millis()).unwrap_or(i64::MAX);
                        CorpseTransformCommit {
                            item: stage.item,
                            definition: stage.definition,
                            lateness_ms: stage.database_now_ms
                                .saturating_add(elapsed_ms)
                                .saturating_sub(stage.due_at_ms)
                                .max(0),
                        }
                    })))
                })
            }).await?
    }
}
