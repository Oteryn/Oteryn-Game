use sqlx::{Postgres, Transaction};
use crate::foundation::WorldId;

pub(crate) async fn latest_boss_boost_epoch(
    tx: &mut Transaction<'_, Postgres>,
    world: WorldId,
    boss_creature_key: &str,
) -> Result<Option<String>, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT b.reset_epoch::text FROM game_world_reset_active a \
         JOIN game_world_daily_boosts b ON b.world_id=a.world_id AND b.reset_epoch<=a.reset_epoch \
         WHERE a.world_id=encode($1,'hex')::uuid AND b.boss_key=$2 \
         ORDER BY b.reset_epoch DESC LIMIT 1",
    )
    .bind(world.as_bytes().as_slice())
    .bind(boss_creature_key)
    .fetch_optional(&mut **tx)
    .await
}
