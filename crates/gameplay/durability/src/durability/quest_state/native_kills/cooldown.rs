//! Convert the room's entry check into a personal wait in the fenced kill transaction.
//! The receipt replay path has already returned before this point.
use super::{CurrentCharacterGameplayFence, NativeQuestDeath, StoredResult};
use oteryn_gameplay_quests::quest::native_kills;
use sqlx::{Postgres, Transaction};

impl NativeQuestDeath {
    pub(in crate::durability::quest_state) async fn charge_cooldown(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        fence: CurrentCharacterGameplayFence,
    ) -> StoredResult<bool> {
        let Some(room) = native_kills::death_cooldown(&self.transition) else {
            return Ok(true);
        };
        // The checked entry has already recorded this character's admission and reset epoch.
        // Preserve both and refuse a missing entry or a second charge on a running timer.
        let result = sqlx::query(
            "UPDATE game_character_boss_cooldowns c
             SET available_at=floor(extract(epoch FROM clock_timestamp())*1000)::bigint + $3
             WHERE c.character_id=encode($1,'hex')::uuid AND c.boss_key=$2
             AND c.available_at <= floor(extract(epoch FROM clock_timestamp())*1000)::bigint
             AND EXISTS (SELECT 1 FROM game_source_boss_admissions a
                         WHERE a.admission=c.admission AND a.boss_key=c.boss_key)",
        )
        .bind(fence.character_id.as_bytes().as_slice())
        .bind(room.boss_key)
        .bind(i64::from(room.cooldown_s) * 1000)
        .execute(&mut **tx)
        .await?;
        Ok(result.rows_affected() == 1)
    }
}
