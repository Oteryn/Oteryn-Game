use super::{Postgres, Result, Transaction};
use crate::foundation::WorldId;

pub(super) async fn current_boosted_epoch(
    tx: &mut Transaction<'_, Postgres>,
    world: WorldId,
    boss_creature_key: &str,
) -> Result<Option<String>> {
    Ok(sqlx::query_scalar(
        "SELECT b.reset_epoch::text FROM game_world_reset_active a \
         JOIN game_world_daily_boosts b USING (world_id, reset_epoch) \
         WHERE a.world_id=encode($1,'hex')::uuid AND b.boss_key=$2",
    )
    .bind(world.as_bytes().as_slice())
    .bind(boss_creature_key)
    .fetch_optional(&mut **tx)
    .await?)
}
