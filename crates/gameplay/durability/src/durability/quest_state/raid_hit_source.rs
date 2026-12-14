use crate::durability::character_progression::CurrentCharacterGameplayFence;
use crate::durability::DurabilityError;
use crate::durability::quest_state::StoredResult;
use crate::foundation::RuntimeScopeRefV1;
use oteryn_gameplay_entities::runtime_actor_carrier::RaidSpawnIdentity;
use sqlx::{Postgres, Transaction};

/// The exact live runtime subject was retained with the committed hit. The
/// immutable placement receipt proves which firing and creature produced it.
pub(super) async fn admits(
    tx: &mut Transaction<'_, Postgres>,
    fence: CurrentCharacterGameplayFence,
    subject: RaidSpawnIdentity,
    raid_key: &str,
    creature: &str,
) -> StoredResult<bool> {
    let RuntimeScopeRefV1::Channel {
        world_id,
        channel_id,
    } = fence.runtime_scope
    else {
        return Ok(false);
    };
    let index = |value| i16::try_from(value).map_err(|_| DurabilityError::InvalidStoredState);
    Ok(sqlx::query_scalar(
        "SELECT EXISTS (
             SELECT 1
             FROM game_world_raid_creature_placements p
             JOIN game_world_raid_creatures c USING (firing_id, channel_id, wave, entry, creature_index)
             JOIN game_world_raid_channel_runs r USING (firing_id, channel_id)
             JOIN game_world_raid_firings f USING (firing_id)
             WHERE f.world_id = encode($1, 'hex')::uuid
               AND p.channel_id = encode($2, 'hex')::uuid
               AND r.owner_generation = $3::text::numeric
               AND f.firing_id = encode($4, 'hex')::uuid
               AND f.raid_key = $5
               AND p.wave = $6 AND p.entry = $7 AND p.creature_index = $8
               AND p.placed AND c.creature_key = $9
         )",
    )
    .bind(world_id.as_bytes().as_slice())
    .bind(channel_id.as_bytes().as_slice())
    .bind(fence.scope_ownership_generation.get().to_string())
    .bind(subject.firing_id.as_slice())
    .bind(raid_key)
    .bind(index(subject.wave)?)
    .bind(index(subject.entry)?)
    .bind(index(subject.index)?)
    .bind(creature)
    .fetch_one(&mut **tx)
    .await?)
}
