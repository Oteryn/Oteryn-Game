use crate::durability::DurabilityError;
use crate::foundation::WorldId;
use sqlx::{Postgres, Transaction};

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
