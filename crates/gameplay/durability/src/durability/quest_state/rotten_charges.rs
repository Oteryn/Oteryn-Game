//! Projection of newly inserted Quest receipts, never a free-standing credit API.
use super::{DurabilityError, QuestSourceAction, StoredResult};
use oteryn_gameplay_quests::quest::rotten_blood::{
    RottenBloodBoss, area_icons::AREA_MAX_COUNT, charges,
};
use sqlx::{Postgres, Transaction};

/// Called only after the current generation and original revision have been
/// proved and a fresh (not replayed) receipt has been inserted. False rolls
/// back the entire transaction, including station cooldowns and effects.
pub(super) async fn project(
    tx: &mut Transaction<'_, Postgres>,
    character: &[u8],
    revision: &str,
    key: &str,
    action: Option<&QuestSourceAction>,
) -> StoredResult<bool> {
    if charges::is_gate(key) {
        return full(tx, character, RottenBloodBoss::Ichgahal.creature_key()).await;
    }
    let (boss, passive) = match action {
        Some(QuestSourceAction::RottenArea(input)) => (input.charge, true),
        None => (charges::station(key), false),
        _ => return Ok(true),
    };
    let Some(boss) = boss else { return Ok(true) };
    let applied = sqlx::query(
        "INSERT INTO game_character_rotten_charges AS current
         (character_id,creature,balance,credit_revision)
         VALUES (encode($1,'hex')::uuid,$2,$3,$4::text::numeric)
         ON CONFLICT (character_id,creature) DO UPDATE
         SET balance=least($5::smallint, current.balance+excluded.balance),
             credit_revision=excluded.credit_revision
         WHERE current.credit_revision < excluded.credit_revision AND current.balance < $5",
    )
    .bind(character)
    .bind(boss.creature_key())
    .bind(i16::from(charges::gain(passive)))
    .bind(revision)
    .bind(i16::from(AREA_MAX_COUNT))
    .execute(&mut **tx)
    .await?
    .rows_affected();
    // A saturated passive clock still advances. A saturated station remains usable.
    Ok(applied == 1 || passive)
}

pub(in crate::durability) async fn full(
    tx: &mut Transaction<'_, Postgres>,
    character: &[u8],
    creature: &str,
) -> StoredResult<bool> {
    let balance: Option<i16> = sqlx::query_scalar(
        "SELECT balance FROM game_character_rotten_charges
         WHERE character_id=encode($1,'hex')::uuid AND creature=$2 FOR UPDATE",
    )
    .bind(character)
    .bind(creature)
    .fetch_optional(&mut **tx)
    .await?;
    Ok(balance == Some(i16::from(AREA_MAX_COUNT)))
}

pub(in crate::durability) async fn spend(
    tx: &mut Transaction<'_, Postgres>,
    character: &[u8],
    creature: &str,
) -> StoredResult<()> {
    let rows = sqlx::query(
        "DELETE FROM game_character_rotten_charges
         WHERE character_id=encode($1,'hex')::uuid AND creature=$2 AND balance=$3",
    )
    .bind(character)
    .bind(creature)
    .bind(i16::from(AREA_MAX_COUNT))
    .execute(&mut **tx)
    .await?
    .rows_affected();
    if rows != 1 {
        return Err(DurabilityError::InvalidStoredState);
    }
    Ok(())
}
