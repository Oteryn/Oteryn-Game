//! Where the current session of a character plays, for a node that serves several Channels.

use super::db::{begin_semantic_transaction, commit_semantic_read};
use super::{DurabilityError, DurabilityRoot};
use sqlx::Row;

/// The current session of one character.
#[derive(Debug)]
pub struct CharacterSessionChannel {
    /// None for a player in an instance or a house.
    pub channel: Option<String>,
    pub session: String,
    pub generation: String,
}

impl DurabilityRoot {
    /// The active session that the admission guard of `character` names in `world`.
    pub async fn read_character_session_channel(
        &self,
        character: [u8; 16],
        world: [u8; 16],
    ) -> Result<Option<CharacterSessionChannel>, DurabilityError> {
        self.issue_semantic_pass_in_turn()
            .await?
            .run(move |holder, deadline| {
                Box::pin(async move {
                    let mut tx = begin_semantic_transaction(holder, deadline).await?;
                    // A character has one guard row, and the guard names one session.
                    let row = sqlx::query(
                        "SELECT s.runtime_scope_channel_id::text AS channel,
                                s.game_session_id::text AS session,
                                s.current_generation::text AS generation
                         FROM game_durability_admission_character_guards c
                         JOIN game_durability_reconnect_sessions s
                           ON s.game_session_id = c.holder_game_session_id
                          AND s.character_id = c.character_id
                         WHERE c.character_id = encode($1,'hex')::uuid
                           AND c.world_id = encode($2,'hex')::uuid
                           AND s.session_state = 2",
                    )
                    .bind(character.as_slice())
                    .bind(world.as_slice())
                    .fetch_optional(&mut *tx)
                    .await?;
                    let current = row
                        .map(|row| {
                            Ok::<_, sqlx::Error>(CharacterSessionChannel {
                                channel: row.try_get("channel")?,
                                session: row.try_get("session")?,
                                generation: row.try_get("generation")?,
                            })
                        })
                        .transpose()?;
                    commit_semantic_read(tx, deadline).await?;
                    Ok(current)
                })
            })
            .await
    }
}
