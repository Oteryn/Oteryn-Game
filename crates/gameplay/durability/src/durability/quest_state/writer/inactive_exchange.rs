//! An absent or retiring save must never be interpreted as an ordinary day.
use crate::durability::{DurabilityError, character_progression::CurrentCharacterGameplayFence};

pub(super) async fn available(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    fence: CurrentCharacterGameplayFence,
    transition: &str,
    epoch: Option<&str>,
) -> Result<bool, DurabilityError> {
    // The character root is already held. Pin the same daily calendar that
    // supplied the inactive decision until consumption and mint commit.
    Ok(sqlx::query_scalar::<_, bool>(
        "SELECT NOT EXISTS (
            SELECT 1 FROM game_quest_reward_sources
            WHERE character_id=encode($3,'hex')::uuid AND transition_key=$4
              AND plan #>> '{weighted_outcome,inactive}'='true')
         FROM game_world_reset_active a JOIN game_world_change_days d USING(world_id, reset_epoch)
         WHERE a.world_id=encode($1,'hex')::uuid AND a.reset_epoch=$2::text::numeric
           AND NOT EXISTS (SELECT 1 FROM game_world_reset_jobs j
                           WHERE j.world_id=a.world_id AND j.phase='RETIRING')
         FOR SHARE OF a,d",
    )
    .bind(fence.runtime_scope.world_id().as_bytes().as_slice())
    .bind(epoch)
    .bind(fence.character_id.as_bytes().as_slice())
    .bind(transition)
    .fetch_optional(&mut **tx)
    .await?
    .unwrap_or(false))
}
