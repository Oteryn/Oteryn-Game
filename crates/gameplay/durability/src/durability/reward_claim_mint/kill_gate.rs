//! Read the character's bounded, monotone counter under the same fence as claim admission.
use crate::domain::CharacterId;
use crate::durability::DurabilityError;

pub(super) async fn permits(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    character: CharacterId,
    claim: &str,
) -> Result<bool, DurabilityError> {
    let Some(counter) = oteryn_gameplay_quests::quest::native_kills::claim_counter(claim)
        .map_err(|_| DurabilityError::InvalidStoredState)?
    else {
        return Ok(true);
    };
    Ok(sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM game_character_quest_tracks
          WHERE character_id=encode($1,'hex')::uuid AND track_key=$2 AND value=$3)",
    )
    .bind(character.as_bytes().as_slice())
    .bind(counter.track)
    .bind(counter.maximum)
    .fetch_one(&mut **tx)
    .await?)
}
