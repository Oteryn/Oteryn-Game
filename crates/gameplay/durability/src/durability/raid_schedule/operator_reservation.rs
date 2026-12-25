//! Reservation lookup for callers already holding the native World raid lock.
use super::WorldId;
use sqlx::PgConnection;

pub(super) async fn pending(
    tx: &mut PgConnection,
    world: WorldId,
    reset_epoch: u64,
) -> Result<Option<String>, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT schedule_id::text FROM game_raid_operator_reservations
         WHERE world_id=encode($1,'hex')::uuid AND reset_epoch=$2::text::numeric
           AND NOT settled AND deadline_ms > floor(extract(epoch FROM clock_timestamp()) * 1000)::bigint
         ORDER BY not_before_ms, game_raid_operator_reservations.schedule_id LIMIT 1",
    )
    .bind(world.as_bytes().as_slice())
    .bind(reset_epoch.to_string())
    .fetch_optional(tx)
    .await
}
