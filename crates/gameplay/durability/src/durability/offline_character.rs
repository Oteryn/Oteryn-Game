//! Offline Character repairs under the same durable recovery, session and position owners.
use super::character_authority::compare_recovery_fence;
use super::character_last_position::{LastPositionCell, LastPositionKey};
use super::{DurabilityError, DurabilityRoot};
use crate::character_recovery_fence::SealedCharacterRecoveryFence;
use crate::domain::CharacterId;
use crate::foundation::{ChannelId, WorldId};
use sqlx::{Postgres, Row, Transaction};

#[derive(Debug)]
pub enum OfflineCharacterError {
    Read(DurabilityError),
    Write(DurabilityError),
    HeldWorld,
    UnknownWorld,
    StaleTarget,
    MissingTemple,
}

pub(super) fn offline_fence_error(error: sqlx::Error) -> OfflineCharacterError {
    use OfflineCharacterError::*;
    match error
        .as_database_error()
        .and_then(|db| db.code())
        .as_deref()
    {
        Some("OA002") => Read(DurabilityError::InvalidStoredState),
        Some("OA003") => UnknownWorld,
        Some("OA004") => HeldWorld,
        Some("OA005") => StaleTarget,
        _ => Read(error.into()),
    }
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
        let target = sqlx::query("SELECT * FROM game_admin_offline_prepare_relocation($1)")
            .bind(canonical)
            .fetch_optional(&mut **tx)
            .await
            .map_err(offline_fence_error)?
            .ok_or(StaleTarget)?;
        if !compare_recovery_fence(&target, seal.record()).map_err(Read)? {
            return Err(StaleTarget);
        }
        let town = target
            .try_get::<Option<i32>, _>("town_id")
            .map_err(offline_fence_error)?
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
