use super::CurrentCharacterGameplayFence;
use crate::durability::DurabilityError;
use oteryn_gameplay_quests::quest::reward_callbacks::mount_grant_key;
use sqlx::{Postgres, Transaction, types::Uuid};

pub(super) async fn eligible(
    tx: &mut Transaction<'_, Postgres>,
    fence: CurrentCharacterGameplayFence,
    mount: &str,
    season: i32,
) -> Result<bool, DurabilityError> {
    let predecessor = if let Some(base) = mount.strip_suffix("_variant") {
        base.to_owned()
    } else if let Some(base) = mount.strip_suffix("_final") {
        format!("{base}_variant")
    } else {
        return Ok(true);
    };
    let grant_key = mount_grant_key(&predecessor);
    // Account ownership identifies the exact immutable receipt even if another
    // character traded in the skull. Its event binds the quest receipt's key.
    let event: Option<Vec<u8>> = sqlx::query_scalar(
        "SELECT receipt.source_event_id
         FROM game_character_roots root
         JOIN game_account_appearance_unlocks fact USING (account_id)
         JOIN game_account_appearance_unlock_receipts receipt
           USING (grant_occurrence_id, account_id, unlock_key)
         WHERE root.character_id = $1 AND fact.unlock_key = $2
           AND receipt.source_kind = 'quest'",
    )
    .bind(Uuid::from_bytes(*fence.character_id.as_bytes()))
    .bind(&grant_key)
    .fetch_optional(&mut **tx)
    .await?;
    let Some(event) = event else {
        return Ok(false);
    };
    let (character, cause, ordinal, transition, recorded_grant): (
        [u8; 16],
        [u8; 16],
        u64,
        String,
        String,
    ) = serde_json::from_slice(&event).map_err(|_| DurabilityError::InvalidStoredState)?;
    if recorded_grant != grant_key {
        return Err(DurabilityError::InvalidStoredState);
    }

    // Older base exchanges recorded only the command time. Resolve it through
    // the Berlin save boundary, using the same December-based year convention.
    let acquired: Option<i32> = sqlx::query_scalar(
        "SELECT coalesce((source.plan->>'winterlight_season')::integer,
                         extract(year FROM (to_timestamp(receipt.committed_at / 1000.0)
                             AT TIME ZONE 'Europe/Berlin') - interval '1 month 6 hours')::integer)
         FROM game_quest_reward_sources source
         JOIN game_character_quest_receipts receipt
           USING (character_id, cause_id, cause_ordinal, transition_key)
         WHERE source.character_id = $1 AND source.cause_id = $2
           AND source.cause_ordinal = $3::text::numeric AND source.transition_key = $4
           AND source.plan->>'mount' = $5 AND source.plan->>'npc' = $6",
    )
    .bind(Uuid::from_bytes(character))
    .bind(Uuid::from_bytes(cause))
    .bind(ordinal.to_string())
    .bind(transition)
    .bind(predecessor)
    .bind(crate::durability::quest_world_callback::frosty_npc())
    .fetch_optional(&mut **tx)
    .await?;
    Ok(acquired.is_some_and(|year| year < season))
}
