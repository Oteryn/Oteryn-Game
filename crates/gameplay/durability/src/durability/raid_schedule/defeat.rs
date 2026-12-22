use crate::durability::DurabilityError;
use crate::foundation::WorldId;
use sqlx::{Postgres, Transaction};
use std::collections::BTreeSet;

pub(crate) async fn first_defeat_epoch(
    tx: &mut Transaction<'_, Postgres>,
    world: WorldId,
    raid_key: &str,
) -> Result<Option<u64>, DurabilityError> {
    let epoch: Option<String> = sqlx::query_scalar(
        "SELECT reset_epoch::text FROM game_world_raid_first_defeats
         WHERE world_id=encode($1,'hex')::uuid AND raid_key=$2",
    )
    .bind(world.as_bytes().as_slice())
    .bind(raid_key)
    .fetch_optional(&mut **tx)
    .await?;
    epoch
        .map(|value| {
            value
                .parse()
                .map_err(|_| DurabilityError::InvalidStoredState)
        })
        .transpose()
}

/// The keys of `raid_keys` this World has already defeated, in one statement.
pub(super) async fn defeated(
    tx: &mut Transaction<'_, Postgres>,
    world: WorldId,
    raid_keys: &[&str],
) -> Result<BTreeSet<String>, DurabilityError> {
    if raid_keys.is_empty() {
        return Ok(BTreeSet::new());
    }
    let defeated: Vec<String> = sqlx::query_scalar(
        "SELECT raid_key FROM game_world_raid_first_defeats
         WHERE world_id=encode($1,'hex')::uuid AND raid_key=ANY($2::text[])",
    )
    .bind(world.as_bytes().as_slice())
    .bind(raid_keys)
    .fetch_all(&mut **tx)
    .await?;
    Ok(defeated.into_iter().collect())
}
