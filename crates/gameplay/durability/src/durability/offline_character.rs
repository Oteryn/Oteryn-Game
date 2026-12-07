//! Offline Character repairs under the same durable recovery, session and position owners.
use super::character_authority::assert_offline_recovery_fence;
use super::character_last_position::{
    LastPositionCell, LastPositionKey, LastPositionWrite, load_last_position, upsert_last_position,
};
use super::db::try_lock_admission_relations;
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
    try_lock_admission_relations(tx).await.map_err(Read)?;
    sqlx::query("LOCK TABLE game_runtime_scope_assignments IN SHARE MODE NOWAIT")
        .execute(&mut **tx)
        .await
        .map_err(|error| Read(error.into()))?;
    let (known, held, valid): (bool, bool, bool) = sqlx::query_as(
        "SELECT EXISTS (SELECT 1 FROM game_runtime_scope_assignments WHERE world_id = encode($1,'hex')::uuid),
          EXISTS (
              SELECT 1 FROM game_runtime_scope_assignments a
              WHERE a.world_id = encode($1,'hex')::uuid AND a.state = 1
                AND NOT EXISTS (
                    SELECT 1 FROM game_node_registrations n
                    JOIN game_node_registration_endings e USING (node_id)
                    WHERE n.node_id = a.holder_node_id
                      AND n.registration_revision = a.holder_registration_revision
                      AND n.state = e.state AND n.ended_at = e.ended_at
                      AND n.superseded_by IS NOT DISTINCT FROM e.superseded_by
                      AND e.ending_revision > n.registration_revision
                )
          ), game_node_registration_history_valid()",
    )
    .bind(world.as_bytes().as_slice())
    .fetch_one(&mut **tx)
    .await
    .map_err(|error| Read(error.into()))?;
    if !valid {
        return Err(Read(DurabilityError::InvalidStoredState));
    }
    if !known {
        return Err(UnknownWorld);
    }
    if held {
        return Err(HeldWorld);
    }
    Ok(())
}

pub struct OfflineTempleReset<'a> {
    pub character: CharacterId,
    pub world: WorldId,
    pub channel: ChannelId,
    pub expected_character_revision: u64,
    pub expected_position_key: LastPositionKey,
    pub map_revision_digest: [u8; 32],
    pub coordinate_frame_digest: [u8; 32],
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
            "SELECT h.town_id FROM game_character_roots r
             LEFT JOIN game_character_home_towns h USING (character_id)
             WHERE r.character_id=encode($1,'hex')::uuid
               AND r.world_id=encode($2,'hex')::uuid AND r.lifecycle=1
               AND r.character_revision=$3::text::numeric
               AND NOT EXISTS (SELECT 1 FROM game_durability_reconnect_sessions s
                   WHERE s.character_id=r.character_id AND s.session_state IN (1,2))
               AND EXISTS (SELECT 1 FROM game_durability_admission_character_guards g
                   WHERE g.character_id=r.character_id AND g.account_id=r.account_id AND g.world_id=r.world_id
                      AND g.lease_generation=$4::text::numeric AND g.holder_game_session_id IS NULL)
               AND NOT EXISTS (SELECT 1 FROM game_character_pending_respawns p WHERE p.character_id=r.character_id)
               AND NOT EXISTS (SELECT 1 FROM game_character_pending_arrivals p WHERE p.character_id=r.character_id)
               AND NOT EXISTS (SELECT 1 FROM game_character_tutorial t WHERE t.character_id=r.character_id AND t.step<>3)
             FOR UPDATE OF r",
        )
        .bind(request.character.as_bytes().as_slice())
        .bind(request.world.as_bytes().as_slice())
        .bind(request.expected_character_revision.to_string())
        .bind(request.expected_position_key.character_lease_generation.to_string())
        .fetch_optional(&mut **tx)
        .await
        .map_err(|error| Read(error.into()))?;
        let town = target
            .ok_or(StaleTarget)?
            .map(|town| u32::try_from(town).map_err(|_| MissingTemple))
            .transpose()?
            .unwrap_or(request.default_town);
        let cell = request
            .temples
            .iter()
            .find(|(id, _)| *id == town)
            .map(|(_, cell)| *cell)
            .ok_or(MissingTemple)?;
        let mut previous = load_last_position(tx, request.character)
            .await
            .map_err(Read)?
            .ok_or(StaleTarget)?;
        if previous.key != request.expected_position_key
            || previous.record.world_id != request.world
            || previous.record.coordinate_frame_digest != request.coordinate_frame_digest
            || previous.record.map_revision_digest != request.map_revision_digest
        {
            return Err(StaleTarget);
        }

        // The landing comes from the same checked map as the stored position.
        // Bind the retained activation to the explicit Channel independently.
        let activation_locked: bool = sqlx::query_scalar(
            "SELECT pg_try_advisory_xact_lock(hashtextextended('oteryn:content-activation:'
                || encode($1,'hex')::uuid::text || ':' || encode($2,'hex')::uuid::text, 0))",
        )
        .bind(request.world.as_bytes().as_slice())
        .bind(request.channel.as_bytes().as_slice())
        .fetch_one(&mut **tx)
        .await
        .map_err(|error| Read(error.into()))?;
        if !activation_locked {
            return Err(StaleTarget);
        }
        let active: Option<Vec<u8>> = sqlx::query_scalar(
            "SELECT server_artifact_digest FROM game_content_activations
             WHERE world_id=encode($1,'hex')::uuid AND channel_id=encode($2,'hex')::uuid
             ORDER BY activation_sequence DESC LIMIT 1",
        )
        .bind(request.world.as_bytes().as_slice())
        .bind(request.channel.as_bytes().as_slice())
        .fetch_optional(&mut **tx)
        .await
        .map_err(|error| Read(error.into()))?;
        if active.as_deref() != Some(previous.record.server_artifact_digest.as_slice()) {
            return Err(StaleTarget);
        }
        let write_sequence = previous
            .key
            .write_sequence
            .checked_add(1)
            .ok_or(StaleTarget)?;
        previous.record.cell = cell;
        let key = LastPositionKey {
            write_sequence,
            ..previous.key
        };
        if upsert_last_position(tx, request.character.as_bytes(), key, &previous.record)
            .await
            .map_err(Write)?
            != LastPositionWrite::Written
        {
            return Err(StaleTarget);
        }
        Ok(cell)
    }
}
