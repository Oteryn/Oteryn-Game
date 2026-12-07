//! Offline Character repairs under the same durable recovery, session and position owners.
use super::character_authority::assert_offline_recovery_fence;
use super::character_last_position::{LastPositionCell, LastPositionKey};
use super::{DurabilityError, DurabilityRoot};
use crate::character_recovery_fence::SealedCharacterRecoveryFence;
use crate::domain::CharacterId;
use crate::foundation::{ChannelId, WorldId};
use sqlx::{Postgres, Transaction};

#[derive(Debug)]
pub enum OfflineCharacterError {
    Read(DurabilityError),
    Write(DurabilityError),
    HeldWorld,
    UnknownWorld,
    StaleTarget,
    MissingTemple,
}

pub async fn lock_offline_world(
    tx: &mut Transaction<'_, Postgres>,
    world: WorldId,
) -> Result<(), OfflineCharacterError> {
    use OfflineCharacterError::*;
    sqlx::query("SELECT game_admin_offline_lock_world(encode($1,'hex')::uuid)")
        .bind(world.as_bytes().as_slice())
        .execute(&mut **tx)
        .await
        .map(|_| ())
        .map_err(|error| {
            match error
                .as_database_error()
                .and_then(|db| db.code())
                .as_deref()
            {
                Some("OA002") => Read(DurabilityError::InvalidStoredState),
                Some("OA003") => UnknownWorld,
                Some("OA004") => HeldWorld,
                _ => Read(error.into()),
            }
        })
}

pub struct OfflineTempleReset<'a> {
    pub character: CharacterId,
    pub world: WorldId,
    pub channel: ChannelId,
    pub expected_character_revision: u64,
    pub expected_position_key: LastPositionKey,
    pub bundle_digest: [u8; 32],
    pub default_town: u32,
    pub temples: &'a [(u32, LastPositionCell)],
}

impl DurabilityRoot {
    /// Reposition the next ordinary admission using the same ordered saved
    /// position writer. Caller owns the receipt and COMMIT.
    pub async fn relocate_offline_character(
        tx: &mut Transaction<'_, Postgres>,
        seal: &SealedCharacterRecoveryFence<'_>,
        request: OfflineTempleReset<'_>,
        canonical: &[u8],
    ) -> Result<LastPositionCell, OfflineCharacterError> {
        use OfflineCharacterError::*;
        assert_offline_recovery_fence(tx, seal.record())
            .await
            .map_err(Read)?;
        lock_offline_world(tx, request.world).await?;

        // Serialize the root against a transfer/deletion. An active or
        // reconnectable session and authored placement obligations keep
        // their own authority. Health/mana and rest survive this repair.
        let target: Option<Option<i32>> = sqlx::query_scalar(
            "SELECT town_id FROM game_admin_offline_lock_character(
                encode($2,'hex')::uuid, encode($1,'hex')::uuid, $3::text::numeric, $4::text::numeric
             )",
        )
        .bind(request.character.as_bytes().as_slice())
        .bind(request.world.as_bytes().as_slice())
        .bind(request.expected_character_revision.to_string())
        .bind(
            request
                .expected_position_key
                .character_lease_generation
                .to_string(),
        )
        .fetch_optional(&mut **tx)
        .await
        .map_err(|error| Read(error.into()))?;
        let town = target
            .ok_or(StaleTarget)?
            .map(|town| u32::try_from(town).map_err(|_| MissingTemple))
            .transpose()?
            .unwrap_or(request.default_town);
        if !request.temples.iter().any(|(id, _)| *id == town) {
            return Err(MissingTemple);
        }
        let (x, y, floor) = sqlx::query_as(
            "SELECT x,y,floor FROM game_admin_offline_relocate(
             encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,
             $4::text::numeric,$5::text::numeric,$6::text::numeric,$7,encode($8,'hex')::uuid,$9,$10)",
        )
        .bind(request.world.as_bytes().as_slice())
        .bind(request.channel.as_bytes().as_slice())
        .bind(request.character.as_bytes().as_slice())
        .bind(request.expected_character_revision.to_string())
        .bind(request.expected_position_key.character_lease_generation.to_string())
        .bind(request.expected_position_key.write_sequence.to_string())
        .bind(request.bundle_digest.as_slice())
        .bind(seal.record().recovery_event_id.as_slice())
        .bind(i64::from(town))
        .bind(canonical)
        .fetch_one(&mut **tx)
        .await
        .map_err(|error| match error.as_database_error().and_then(|db| db.code()).as_deref() {
            Some("OA005") => StaleTarget,
            Some("OA007") => MissingTemple,
            _ => Write(error.into()),
        })?;
        Ok(LastPositionCell { x, y, floor })
    }
}
