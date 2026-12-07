//! Read the scheduler's committed active instances for a current Channel owner.
use super::{
    DurabilityError, DurabilityRoot,
    db::{begin_observation_transaction, commit_semantic_read},
    runtime_scope_assignment::{NodeIncarnationProof, observe_current_incarnation},
};
use crate::foundation::{RuntimeScopeRefV1, ScopeOwnershipGeneration};
use oteryn_gameplay_native_admission_source::event_instances::{MAX_INSTANCES, Snapshot};
use sqlx::types::Json;

impl DurabilityRoot {
    /// `None` means that current ownership, readiness or the reset epoch could
    /// not be established. A successful empty snapshot has all three facts.
    pub async fn observe_event_instances(
        &self,
        scope: RuntimeScopeRefV1,
        node: &NodeIncarnationProof,
        generation: ScopeOwnershipGeneration,
    ) -> Result<Option<Snapshot>, DurabilityError> {
        let RuntimeScopeRefV1::Channel {
            world_id,
            channel_id,
        } = scope
        else {
            return Err(DurabilityError::InvalidConfiguration);
        };
        let node = node.clone();
        self.try_issue_background_semantic_pass()?
            .run(move |holder, deadline| {
                Box::pin(async move {
                    let mut tx = begin_observation_transaction(holder, deadline).await?;
                    if !observe_current_incarnation(&mut tx, &node).await? {
                        commit_semantic_read(tx, deadline).await?;
                        return Ok(None);
                    }
                    let fact = node.fact();
                    let snapshot: Option<Json<Snapshot>> = sqlx::query_scalar(OBSERVE)
                        .bind(world_id.as_bytes().as_slice())
                        .bind(channel_id.as_bytes().as_slice())
                        .bind(fact.node_id().as_bytes().as_slice())
                        .bind(fact.registration_revision().to_string())
                        .bind(generation.get().to_string())
                        .bind(i64::from(MAX_INSTANCES) + 1)
                        .fetch_optional(&mut *tx)
                        .await?;
                    commit_semantic_read(tx, deadline).await?;
                    Ok(snapshot.map(|snapshot| snapshot.0))
                })
            })
            .await
    }
}

// A single MVCC snapshot binds current readiness and reset to the scheduler's
// state and frozen Channel targets. The extra row makes overflow visible to the
// encoder, which refuses the entire report rather than publishing a partial list.
const OBSERVE: &str = r#"
    SELECT jsonb_build_object(
        'readiness_source_revision', g.source_revision::text,
        'reset_epoch', r.reset_epoch::text,
        'observed_at_ms', stamp.now_ms::text,
        'active_instances', COALESCE((
            SELECT jsonb_agg(jsonb_build_object(
                'event_instance_id', event.firing_id::text,
                'event_definition_id', event.raid_key,
                'bundle_digest', encode(event.bundle_digest, 'hex'),
                'fired_at_ms', event.fired_at_ms::text,
                'deadline_ms', event.deadline_ms::text
            ) ORDER BY event.firing_id)
            FROM (
                SELECT f.firing_id, f.raid_key, f.bundle_digest, f.fired_at_ms, f.deadline_ms
                FROM game_world_raid_targets t
                JOIN game_world_raid_firings f USING (firing_id)
                WHERE t.channel_id = a.channel_id
                  AND t.owner_generation = a.ownership_generation
                  AND f.world_id = a.world_id AND f.reset_epoch = r.reset_epoch
                  AND f.state = 1 AND f.fired_at_ms <= stamp.now_ms AND f.deadline_ms > stamp.now_ms
                ORDER BY f.firing_id
                LIMIT $6
            ) event
        ), '[]'::jsonb)
    )
    FROM game_runtime_scope_assignments a
    JOIN game_durability_admission_runtime_guards g USING (scope_key, ownership_generation)
    JOIN game_world_reset_active r USING (world_id)
    CROSS JOIN (SELECT floor(extract(epoch FROM transaction_timestamp()) * 1000)::bigint AS now_ms) stamp
    WHERE a.scope_key = decode('01', 'hex') || $1::bytea || $2::bytea
      AND a.holder_node_id = encode($3, 'hex')::uuid
      AND a.holder_registration_revision = $4::text::numeric
      AND a.ownership_generation = $5::text::numeric
      AND a.state = 1 AND g.ready AND r.reset_epoch > 0
      AND game_runtime_scope_assignment_observation_valid(a.scope_key)
"#;
