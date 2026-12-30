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

/// Ordered pours leave a shared marker until the next world reset. The primary
/// key serializes simultaneous users. A losing insert never empties its vessel.
pub(super) async fn mark(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    world: WorldId,
    channel: ChannelId,
    key: &str,
    epoch: u64,
    index: u8,
    write: bool,
) -> Result<bool, DurabilityError> {
    let key = format!("{key}/{epoch}/{index}");
    if !write {
        return admit(tx, world, channel, &key, 0, false).await;
    }
    Ok(sqlx::query(
        "INSERT INTO game_quest_passage_windows
 (world_id,channel_id,transition_key,opened_ms,expires_ms)
 VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,$3,
 floor(extract(epoch FROM clock_timestamp())*1000)::bigint,$4)
 ON CONFLICT DO NOTHING",
    )
    .bind(world.as_bytes().as_slice())
    .bind(channel.as_bytes().as_slice())
    .bind(key)
    .bind(i64::MAX)
    .execute(&mut **tx)
    .await?
    .rows_affected()
        == 1)
}
