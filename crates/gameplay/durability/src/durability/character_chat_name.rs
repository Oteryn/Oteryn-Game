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

pub struct SessionChatSpeaker {
    pub name: CharacterName,
    pub character: CharacterId,
    pub level: u32,
    pub sex: Option<crate::domain::appearance::Sex>,
    /// Database clock (µs), spam offence times and mute deadline (CHAT-0 §6).
    pub spam_mute: (u64, Vec<u64>, Option<u64>),
}

impl DurabilityRoot {
    /// The speaker used to open the chat and NPC snapshots. Read identity,
    /// level and sex under the same active session and recovery observation.
    pub async fn observe_session_chat_speaker(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        session: GameSessionId,
    ) -> Result<Option<SessionChatSpeaker>, CharacterAuthorityError> {
        let recovery = authority.record_for(self)?;
        let store = super::fresh_admission::FreshAdmissionStore::from_root(self.clone());
        self.try_issue_semantic_pass()?
            .run(move |holder, deadline| {
                Box::pin(async move {
                    let mut tx = begin_observation_transaction(holder, deadline).await?;
                    observe_recovery_fence(&mut tx, &recovery).await?;
                    let current =
                        current_gameplay_fence_in_transaction(&store, &mut tx, session, true).await;
                    let character = match current {
                        Ok(Some(fence)) => fence.character_id,
                        Ok(None) => {
                            commit_semantic_read(tx, deadline).await?;
                            return Ok(Ok(None));
                        }
                        Err(CharacterAuthorityError::Unavailable(error)) => return Err(error),
                        Err(error) => return Ok(Err(error)),
                    };
                    let identity: Option<(String, Option<i16>)> = sqlx::query_as(
                        "SELECT name, sex FROM game_character_roots
                         WHERE character_id=encode($1,'hex')::uuid AND lifecycle=1",
                    )
                    .bind(character.as_bytes().as_slice())
                    .fetch_optional(&mut *tx)
                    .await?;
                    let Some((name, sex)) = identity.and_then(|(name, sex)| {
                        CharacterName::parse(&name).ok().map(|name| (name, sex))
                    }) else {
                        commit_semantic_read(tx, deadline).await?;
                        return Ok(Ok(None));
                    };
                    let level = super::character_progression::read_current_progression(
                        &mut tx, character,
                    )
                    .await?
                    .map_or(1, |progress| progress.level);
                    let sex = match sex {
                        Some(1) => Some(crate::domain::appearance::Sex::Female),
                        Some(2) => Some(crate::domain::appearance::Sex::Male),
                        _ => None,
                    };
                    let spam_mute =
                        super::chat_public::read_chat_spam_mute(&mut tx, character.as_bytes())
                            .await?;
                    commit_semantic_read(tx, deadline).await?;
                    Ok(Ok(Some(SessionChatSpeaker {
                        name, character, level, sex, spam_mute,
                    })))
                })
            })
            .await?
    }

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
