//! What the shared World-change projection was made from, read without a lock.
use super::shared_objects;
use crate::durability::character_authority::{
    ReconciledCharacterAuthority, observe_recovery_fence,
};
use crate::durability::character_progression::observe_runtime_scope_fence;
use crate::durability::db::{begin_observation_transaction, commit_semantic_read};
use crate::durability::runtime_scope_assignment::NodeIncarnationProof;
use crate::durability::{DurabilityError, DurabilityRoot};
use crate::foundation::{RuntimeScopeRefV1, ScopeOwnershipGeneration};
use oteryn_gameplay_quests::quest::lightbearer;
use oteryn_gameplay_world_change::counter::ordered_use::mummy;

/// The versions of the rows behind one projection. Every committed write of such a row
/// changes its version, whichever Channel, process or staff command made it. The passed
/// deadlines are in it too, so a phase that ends by the clock also reads as a change.
///
/// The qualification of one spectator is not in it: a Channel that has a spectator in an
/// open gate projects on every tick.
#[derive(Debug, PartialEq, Eq)]
pub struct WorldChangeInputs {
    rows: String,
    used_sources: u8,
}

const ROWS: &str = "SELECT concat_ws('|',
    coalesce((SELECT a.reset_epoch::text FROM game_world_reset_active a WHERE a.world_id=w.id),'-'),
    (SELECT count(*) FROM game_world_reset_jobs j WHERE j.world_id=w.id AND j.phase='RETIRING'),
    coalesce((SELECT d.xmin::text FROM game_world_change_days d
        WHERE d.world_id=w.id AND d.reset_epoch=w.epoch),'-'),
    (SELECT concat_ws(':',count(*),sum(c.xmin::text::bigint),
            count(*) FILTER (WHERE (c.state->>'deadline_ms')::bigint<=w.now_ms))
        FROM game_world_change_counters c WHERE c.world_id=w.id),
    (SELECT concat_ws(':',count(*),sum(e.xmin::text::bigint)) FROM game_world_change_escort_actions e
        WHERE e.world_id=w.id AND e.reset_epoch=w.epoch),
    coalesce((SELECT concat_ws(':',t.xmin::text,t.ends_at_ms<=w.now_ms,t.rewards_until_ms<=w.now_ms,
            (SELECT count(*) FROM unnest(t.deadlines_ms) deadline WHERE deadline<=w.now_ms))
        FROM game_world_timed_objects t
        WHERE t.world_id=w.id AND t.event_key=$3 AND t.starts_at_ms<=w.now_ms
        ORDER BY t.starts_at_ms DESC LIMIT 1),'-'),
    coalesce((SELECT u.xmin::text FROM game_world_change_ordered_use u
        WHERE u.world_id=w.id AND u.change_key=$4 AND u.reset_epoch=w.epoch),'-'))
    FROM (SELECT encode($1,'hex')::uuid AS id,$2::text::numeric AS epoch,
        floor(extract(epoch FROM clock_timestamp())*1000)::bigint AS now_ms) w";

impl DurabilityRoot {
    /// Read before [`Self::project_world_change_counters`]: while a later read is equal,
    /// that projection still holds.
    pub async fn observe_world_change_inputs(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        scope: RuntimeScopeRefV1,
        generation: ScopeOwnershipGeneration,
        epoch: u64,
    ) -> Result<WorldChangeInputs, DurabilityError> {
        let recovery = authority
            .record_for(self)
            .map_err(|_| DurabilityError::Unavailable)?;
        let node = node.clone();
        let world = scope.world_id();
        self.run_pooled_read(&mut (), move |connection, deadline, ()| {
            Box::pin(async move {
                let mut tx = begin_observation_transaction(connection, deadline).await?;
                observe_recovery_fence(&mut tx, &recovery).await?;
                if !observe_runtime_scope_fence(&mut tx, scope, generation, &node).await? {
                    return Err(DurabilityError::Unavailable);
                }
                let rows = sqlx::query_scalar(ROWS)
                    .bind(world.as_bytes().as_slice())
                    .bind(epoch.to_string())
                    .bind(lightbearer::EVENT)
                    .bind(mummy::KEY)
                    .fetch_one(&mut *tx)
                    .await?;
                let used_sources = shared_objects::used_sources_mask(&mut tx, world, epoch).await?;
                commit_semantic_read(tx, deadline).await?;
                Ok(WorldChangeInputs { rows, used_sources })
            })
        })
        .await
    }
}
