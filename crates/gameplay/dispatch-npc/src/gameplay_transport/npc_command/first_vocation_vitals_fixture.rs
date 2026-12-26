//! Test-only access to the existing private topic for lost-acknowledgement replay.
use super::*;
use oteryn_gameplay_dispatch_core::gameplay_transport::vocation_choice::NpcVocationConversation;

impl NpcConversations {
    pub fn vocation_topic_for_test(
        &self,
        session: GameSessionId,
    ) -> Option<NpcVocationConversation> {
        self.sessions.lock().ok()?.get(&session)?.vocation.clone()
    }

    pub fn restore_vocation_topic_for_test(
        &self,
        session: GameSessionId,
        topic: NpcVocationConversation,
    ) -> bool {
        let Ok(mut sessions) = self.sessions.lock() else {
            return false;
        };
        let Some(state) = sessions.get_mut(&session) else {
            return false;
        };
        state.vocation = Some(topic);
        true
    }
}
