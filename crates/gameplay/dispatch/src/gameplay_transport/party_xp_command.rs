//! Registers the shared experience command of `oteryn-gameplay-dispatch-social`.
use super::ComposedFreshAdmission;
#[cfg(test)]
use crate::foundation::{ExactActorRef, GameSessionId};
#[cfg(test)]
use oteryn_protocol_oteryn::chat::{ChatIntent, ChatIntentResult};

impl ComposedFreshAdmission<'_, '_, '_> {
    #[cfg(test)]
    pub(super) async fn party_shared_xp_chat_command(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        command_id: u64,
        intent: &ChatIntent,
    ) -> Option<ChatIntentResult> {
        self.social()
            .party_shared_xp_chat_command(actor, session, command_id, intent)
            .await
    }
}
