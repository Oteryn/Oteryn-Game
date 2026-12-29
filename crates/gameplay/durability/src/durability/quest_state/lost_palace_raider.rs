//! Settle the two personal palace milestones in either completion order.
use super::{CharacterId, DurabilityError};
use crate::durability::account_achievement::EARNED_AWARDS;

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Milestones {
    pub(super) report: &'static str,
    pub(super) orchid: &'static str,
    orchid_count: &'static str,
    orchid_minimum: i64,
    lost_brother: &'static str,
    report_minimum: i64,
    event: &'static str,
}

/// Both callers have written their track under the character root lock.
pub(super) async fn earn(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    character: CharacterId,
) -> Result<(), DurabilityError> {
    let milestones = &super::writer::WRITER.palace;
    let event: Option<Vec<u8>> = sqlx::query_scalar(
        "SELECT uuid_send(account_id) || uuid_send(character_id) FROM game_character_roots
          WHERE character_id = encode($1,'hex')::uuid
            AND 2 = (SELECT count(*) FROM game_character_quest_tracks
          WHERE character_id = encode($1,'hex')::uuid
            AND ((track_key = $2 AND value >= $4)
              OR (track_key = $3 AND value >= $5)))",
    )
    .bind(character.as_bytes().as_slice())
    .bind(milestones.orchid_count)
    .bind(milestones.lost_brother)
    .bind(milestones.orchid_minimum)
    .bind(milestones.report_minimum)
    .fetch_optional(&mut **tx)
    .await?;
    if let Some(event) = event {
        super::super::account_achievement::grant_missing(
            tx,
            character,
            &[EARNED_AWARDS.lost_palace],
            milestones.event,
            &event,
        )
        .await?;
    }
    Ok(())
}
