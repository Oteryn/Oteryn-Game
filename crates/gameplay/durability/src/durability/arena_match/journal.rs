//! Read the journal facts from arena-owned records under the Character root lock.
use super::DurabilityError;
use crate::domain::CharacterId;
use oteryn_gameplay_quests::quest::barbarian_arena::journal::RankProgress;
use sqlx::{Postgres, Transaction};

pub(in crate::durability) async fn read(
    tx: &mut Transaction<'_, Postgres>,
    character: CharacterId,
) -> Result<RankProgress, DurabilityError> {
    let (entered, completed): (i16, i16) = sqlx::query_as(
        "SELECT COALESCE((SELECT rank FROM game_arena_entry_receipts WHERE character_id=$1
                          ORDER BY committed_character_revision DESC LIMIT 1), 0)::smallint,
                COALESCE((SELECT (body->>'completed')::smallint FROM game_character_arena_matches WHERE character_id=$1), 0)::smallint",
    )
    .bind(sqlx::types::Uuid::from_bytes(*character.as_bytes()))
    .fetch_one(&mut **tx)
    .await?;
    let mut progress = RankProgress::default();
    progress.observe(
        u8::try_from(entered).map_err(|_| DurabilityError::InvalidStoredState)?,
        u8::try_from(completed).map_err(|_| DurabilityError::InvalidStoredState)?,
    );
    Ok(progress)
}
