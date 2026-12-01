use super::*;
use oteryn_gameplay_dispatch_core::npccmd_seam::NpcConversationView;

pub use oteryn_gameplay_dispatch_npccmd::service_context::{
    at_placement, live_npc, npc_in_talk_range, speaker_position,
};

impl NpcConversationView for ChatRuntime {
    fn engaged(&self, session: GameSessionId) -> Option<ExactActorRef> {
        self.engaged(session)
    }

    fn npc_talk(&self) -> Option<&oteryn_gameplay_npc::npc_talk::NpcTalkBook> {
        self.npc_talk()
    }

    fn npc_conversation_generation(&self, session: GameSessionId) -> Option<u64> {
        self.npc_conversation_generation(session)
    }
}

impl NpcConversations {
    pub(in crate::gameplay_transport) fn current_npc(
        &self,
        chat: &ChatRuntime,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        session: GameSessionId,
        intent: &NpcTalkIntent,
    ) -> Option<(u64, u64, String)> {
        oteryn_gameplay_dispatch_npccmd::service_context::current_npc(
            chat, runtime, actor, session, intent,
        )
    }
}
