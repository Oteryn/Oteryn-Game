use super::DurabilityError;
use crate::foundation::{ChannelId, WorldId};

/// A paid arrival starts the window. A guest may use it without extending it.
pub(super) async fn admit(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    world: WorldId,
    channel: ChannelId,
    key: &str,
    seconds: u32,
    paying: bool,
) -> Result<bool, DurabilityError> {
    let world = world.as_bytes();
    let channel = channel.as_bytes();
    if !paying {
        return Ok(sqlx::query_scalar(
            "SELECT EXISTS (SELECT FROM game_quest_passage_windows
             WHERE world_id=encode($1,'hex')::uuid AND channel_id=encode($2,'hex')::uuid
             AND transition_key=$3 AND expires_ms > extract(epoch FROM clock_timestamp()) * 1000)",
        )
        .bind(world.as_slice())
        .bind(channel.as_slice())
        .bind(key)
        .fetch_one(&mut **tx)
        .await?);
    }
    sqlx::query(
        "WITH now_ms AS (SELECT floor(extract(epoch FROM clock_timestamp())*1000)::bigint AS ms)
         INSERT INTO game_quest_passage_windows AS w
             (world_id,channel_id,transition_key,opened_ms,expires_ms)
         SELECT encode($1,'hex')::uuid,encode($2,'hex')::uuid,$3,ms,ms+$4 FROM now_ms
         ON CONFLICT (world_id,channel_id,transition_key) DO UPDATE
         SET opened_ms=excluded.opened_ms, expires_ms=excluded.expires_ms
         WHERE w.expires_ms < excluded.expires_ms",
    )
    .bind(world.as_slice())
    .bind(channel.as_slice())
    .bind(key)
    .bind(i64::from(seconds) * 1000)
    .execute(&mut **tx)
    .await?;
    Ok(true)
}
