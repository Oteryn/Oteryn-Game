//! The caller holds the fenced Character root after the historical receipt lookup.
use super::{CurrentCharacterGameplayFence, DurabilityError};

pub(super) async fn already_carried(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    fence: CurrentCharacterGameplayFence,
    item: &str,
) -> Result<bool, DurabilityError> {
    Ok(sqlx::query_scalar(
        "SELECT EXISTS (
            SELECT 1 FROM game_quest_callback_carried(encode($1,'hex')::uuid,encode($2,'hex')::uuid) c
            JOIN game_item_instances i ON i.item_instance_id=c.item
            LEFT JOIN game_spell_item_temporal_schedules t ON t.item_instance_id=i.item_instance_id
            WHERE i.lifecycle=1 AND i.definition_production_key=$3
              AND (t.item_instance_id IS NULL OR t.expires_at_unix_ms>floor(extract(epoch FROM statement_timestamp())*1000)::bigint)
            FOR UPDATE OF i)",
    )
    .bind(fence.character_id.as_bytes().as_slice())
    .bind(fence.runtime_scope.world_id().as_bytes().as_slice())
    .bind(item)
    .fetch_one(&mut **tx)
    .await?)
}
