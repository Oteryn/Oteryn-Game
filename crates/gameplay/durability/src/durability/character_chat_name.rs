//! The current durable name of one Character, for the speaker name of a chat line (CHAT-WIRE-1).
//!
//! Display names for fresh admission and live entity visibility, read under the existing
//! Character recovery authority.

use super::{DurabilityError, DurabilityRoot};
use super::character_authority::{
    CharacterAuthorityError, ReconciledCharacterAuthority, assert_recovery_fence,
    current_gameplay_fence_in_transaction, observe_recovery_fence,
};
use super::db::{begin_observation_transaction, begin_semantic_transaction, commit_semantic_read};
use crate::domain::CharacterId;
use crate::domain::character_name::CharacterName;
use crate::foundation::GameSessionId;
use sqlx::{Postgres, Row, Transaction};

impl DurabilityRoot {
    /// The name of the active Character `character_id`; `None` when it has no active root or
    /// the stored name does not parse.
    pub async fn read_character_chat_name(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        character_id: CharacterId,
    ) -> Result<Option<CharacterName>, CharacterAuthorityError> {
        let character = *character_id.as_bytes();
        let recovery = authority.record_for(self)?;
        self.try_issue_semantic_pass()?
            .run(move |holder, deadline| {
                Box::pin(async move {
                    let mut tx = begin_semantic_transaction(holder, deadline).await?;
                    assert_recovery_fence(&mut tx, &recovery).await?;
                    let name = read_active_character_name(&mut tx, character).await?;
                    commit_semantic_read(tx, deadline).await?;
                    Ok(Ok(name))
                })
            })
            .await?
    }

    /// Entity visibility needs the current name of the bound session. Observe both in one pass.
    pub async fn observe_session_character_name(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        session: GameSessionId,
    ) -> Result<Option<CharacterName>, CharacterAuthorityError> {
        let recovery = authority.record_for(self)?;
        let store = super::fresh_admission::FreshAdmissionStore::from_root(self.clone());
        self.try_issue_semantic_pass()?
            .run(move |holder, deadline| {
                Box::pin(async move {
                    let mut tx = begin_observation_transaction(holder, deadline).await?;
                    observe_recovery_fence(&mut tx, &recovery).await?;
                    let current =
                        current_gameplay_fence_in_transaction(&store, &mut tx, session, true)
                            .await;
                    let name = match current {
                        Ok(Some(fence)) => {
                            read_active_character_name(&mut tx, *fence.character_id.as_bytes())
                                .await?
                        }
                        Ok(None) => None,
                        Err(CharacterAuthorityError::Unavailable(error)) => return Err(error),
                        Err(error) => return Ok(Err(error)),
                    };
                    commit_semantic_read(tx, deadline).await?;
                    Ok(Ok(name))
                })
            })
            .await?
    }
}

async fn read_active_character_name(
    tx: &mut Transaction<'_, Postgres>,
    character: [u8; 16],
) -> Result<Option<CharacterName>, DurabilityError> {
    let name: Option<String> = sqlx::query_scalar(
        "SELECT name FROM game_character_roots \
         WHERE character_id = encode($1, 'hex')::uuid AND lifecycle = 1",
    )
    .bind(character.as_slice())
    .fetch_optional(&mut **tx)
    .await?;
    Ok(name.and_then(|name| CharacterName::parse(&name).ok()))
}

/// Read the caster's display name while retaining the caller's Character root share lock.
/// The caller supplies its already fenced Character identity and keeps the transaction open.
pub async fn read_character_name_for_share_in_transaction(
    tx: &mut Transaction<'_, Postgres>,
    character: &[u8; 16],
) -> Result<String, sqlx::Error> {
    sqlx::query(
        "SELECT name FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid FOR SHARE",
    )
    .bind(character.as_slice())
    .fetch_one(&mut **tx)
    .await?
    .try_get("name")
}
