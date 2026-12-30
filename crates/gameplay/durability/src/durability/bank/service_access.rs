//! The bank operation and its prompt both check the same monotone quest
//! predicate. Already committed receipts are replayed before this check.
use super::{CurrentCharacterItemFence, DurabilityError};
use oteryn_gameplay_content::content::npc_catalogue::quest_shops::settlement;

pub(super) async fn permitted(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    fence: &CurrentCharacterItemFence,
    npc: Option<&str>,
) -> Result<bool, DurabilityError> {
    let Some(npc) = npc else { return Ok(true) };
    let Some(rule) = settlement::gate(npc).map_err(|_| DurabilityError::InvalidStoredState)? else {
        return Ok(true);
    };
    let value:Option<i64>=sqlx::query_scalar("SELECT value FROM game_character_quest_tracks WHERE character_id=encode($1,'hex')::uuid AND quest_key=$2 AND track_key=$3")
 .bind(fence.character_id.as_bytes().as_slice()).bind(rule.quest).bind(rule.track).fetch_optional(&mut **tx).await?;
    Ok(value.is_some_and(|value| value >= rule.minimum))
}
