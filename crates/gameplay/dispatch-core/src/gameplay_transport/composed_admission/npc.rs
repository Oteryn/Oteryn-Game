//! Core part of `gameplay_transport::composed_admission::npc`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::super::ConnectionIdentifiers;
use super::*;

impl AdmissionOwners<'_, '_, '_> {
    pub async fn npc_speaker_sex(
        &self,
        session: GameSessionId,
    ) -> Option<crate::domain::appearance::Sex> {
        use crate::durability::character_authority::CharacterAuthorityError;
        // Without the answer the conversation addresses the player wrongly to its end, so a busy
        // database is asked again.
        let budget = super::AdmissionRetryBudget::for_command(self.root);
        let fence = budget
            .retry_durability("npc_speaker_fence", || async {
                let read = self
                    .root
                    .observe_current_gameplay_fence(self.character, session, true)
                    .await;
                match read {
                    Ok(fence) => Ok(fence),
                    Err(CharacterAuthorityError::Unavailable(error)) => Err(error),
                    Err(_) => Ok(None),
                }
            })
            .await
            .ok()??;
        budget
            .retry_durability("npc_speaker_sex", || {
                self.root
                    .read_character_sex(self.character, fence.character_id)
            })
            .await
            .ok()
    }

    pub fn reset_npc_session(
        &self,
        session: GameSessionId,
        sex: Option<crate::domain::appearance::Sex>,
    ) {
        if let Some(sex) = sex {
            self.states.chat.set_female_npc_speaker(
                session,
                matches!(sex, crate::domain::appearance::Sex::Female),
            );
        }
        self.states.npc_conversations.cancel_bank(session);
        self.states.chat.set_npc_service(session);
    }
}

impl AdmissionOwners<'_, '_, '_> {
    pub async fn open_snapshot_chat(
        &self,
        actor: ExactActorRef,
        admitted: AdmittedSession,
        chat: bool,
        npc: bool,
    ) -> Result<oteryn_protocol_oteryn::chat::ChatRoomSet, AdmissionRefusal> {
        let session = admitted.game_session_id;
        let (speaker, sex) = if self.states.chat.knows(session) {
            let sex = if npc {
                self.npc_speaker_sex(session).await
            } else {
                None
            };
            (None, sex)
        } else {
            let retry = AdmissionRetryBudget::for_foreground_command(self.root)
                .map_err(|_| AdmissionRefusal::Unavailable)?;
            let (facts, limiter) = Box::pin(self.chat_admission_details(session, &retry))
                .await
                .map_err(|_| AdmissionRefusal::Unavailable)?;
            let sex = if npc { facts.sex } else { None };
            (
                Some((
                    facts.name.as_str().to_owned(),
                    *facts.character.as_bytes(),
                    facts.level,
                    limiter,
                )),
                sex,
            )
        };
        // Keep the generation owner through every synchronous mutation. Recovery
        // publishes its successor generation under this same lock.
        let _transport = self
            .await_current_join_transport(actor, admitted)
            .await
            .ok_or(AdmissionRefusal::Rejected)?;
        if !self.states.chat.knows(session) {
            let (name, character, level, limiter) = speaker.ok_or(AdmissionRefusal::Unavailable)?;
            self.states
                .chat
                .admit_limiter(session, &name, Some(character), limiter);
            self.states.chat.admit_level(session, level);
        }
        if chat {
            self.states.chat.refresh(session);
        }
        if npc {
            self.reset_npc_session(session, sex);
        }
        Ok(self.states.chat.show_rooms(session))
    }

    pub async fn open_npc_session(&self, session: GameSessionId) {
        // A client without chat still has a conversation state, held with the chat session.
        if !self.states.chat.knows(session) {
            self.chat_open(session).await;
        }
        let sex = self.npc_speaker_sex(session).await;
        self.reset_npc_session(session, sex);
    }
}
