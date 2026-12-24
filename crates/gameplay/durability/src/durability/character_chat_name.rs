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
        self.run_pooled_read(&mut (), move |connection, deadline, ()| {
                Box::pin(async move {
                    let mut tx = begin_observation_transaction(connection, deadline).await?;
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
                    // The recovery and current session are already proved in
                    // this repeatable read. Read the three mutable speaker
                    // projections from the same statement and keep all decoders.
                    let speaker = sqlx::query(
                        "SELECT r.name, r.sex, p.character_id IS NOT NULL AS has_progression, \
                                p.character_revision::text, p.level, p.total_experience, \
                                p.profile_revision, p.ruleset_revision, p.content_revision, \
                                p.simulation_revision, p.evidence_revision, p.declaration_revision, \
                                p.policy_revision, p.reward_revision, \
                                floor(extract(epoch FROM clock_timestamp())*1000000)::bigint AS db_now, \
                                COALESCE(m.offence_times, ARRAY[]::bigint[]) AS offences, m.muted_until \
                           FROM game_character_roots r \
                           LEFT JOIN game_character_progression_state p USING (character_id) \
                           LEFT JOIN game_character_chat_mutes m USING (character_id) \
                          WHERE r.character_id=encode($1,'hex')::uuid AND r.lifecycle=1",
                    )
                    .bind(character.as_bytes().as_slice())
                    .fetch_optional(&mut *tx)
                    .await?;
                    let Some(speaker) = speaker else {
                        commit_semantic_read(tx, deadline).await?;
                        return Ok(Ok(None));
                    };
                    let raw_name: String = speaker.try_get("name")?;
                    let raw_sex: Option<i16> = speaker.try_get("sex")?;
                    let Ok(name) = CharacterName::parse(&raw_name) else {
                        commit_semantic_read(tx, deadline).await?;
                        return Ok(Ok(None));
                    };
                    let level = if speaker.try_get::<bool, _>("has_progression")? {
                        super::character_progression::decode_state(&speaker, character)?.level
                    } else {
                        1
                    };
                    let sex = match raw_sex {
                        Some(1) => Some(crate::domain::appearance::Sex::Female),
                        Some(2) => Some(crate::domain::appearance::Sex::Male),
                        _ => None,
                    };
                    let spam_mute = super::chat_public::decode_chat_spam_mute(
                        speaker.try_get("db_now")?,
                        speaker.try_get("offences")?,
                        speaker.try_get("muted_until")?,
                    )?;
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
        self.issue_semantic_pass_in_turn()
            .await?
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
        self.run_pooled_read(&mut (), move |connection, deadline, ()| {
                Box::pin(async move {
                    let mut tx = begin_observation_transaction(connection, deadline).await?;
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
