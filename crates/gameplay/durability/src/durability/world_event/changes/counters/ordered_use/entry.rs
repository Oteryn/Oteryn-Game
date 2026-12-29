//! Personal grants and World progress share the same fenced transaction.
use super::*;

impl Scope {
    pub(super) async fn grant_entry(
        self,
        tx: &mut Transaction<'_, Postgres>,
        character: crate::domain::CharacterId,
    ) -> Result<(), DurabilityError> {
        sqlx::query(
            "INSERT INTO game_world_change_entry_credits(character_id,world_id,change_key,credits)
             VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,$3,$4)
             ON CONFLICT(character_id,world_id,change_key) DO UPDATE
             SET credits=game_world_change_entry_credits.credits+EXCLUDED.credits",
        )
        .bind(character.as_bytes().as_slice())
        .bind(self.world.as_bytes().as_slice())
        .bind(self.event.key)
        .bind(i64::from(self.event.entry_credits))
        .execute(&mut **tx)
        .await?;
        Ok(())
    }
}
