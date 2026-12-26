//! Core part of `gameplay_transport::composed_admission::npc`, moved unchanged from `oteryn-gameplay-dispatch`.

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
