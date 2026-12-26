//! Core part of `gameplay_transport::vocation_choice`, moved unchanged from `oteryn-gameplay-dispatch`.

use crate::foundation::ExactActorRef;
use crate::foundation::GameSessionId;
use crate::gameplay_transport::chat_intent::ChatRuntime;

impl oteryn_gameplay_npc::vocation_choice::NpcDialogueOwner for ChatRuntime {
    fn converse<R>(
        &self,
        session: GameSessionId,
        f: impl FnOnce(&mut Option<ExactActorRef>) -> R,
    ) -> Option<R> {
        ChatRuntime::converse(self, session, f)
    }

    fn engaged(&self, session: GameSessionId) -> Option<ExactActorRef> {
        ChatRuntime::engaged(self, session)
    }

    fn end_engagement(&self, session: GameSessionId, npc: ExactActorRef) {
        ChatRuntime::end_engagement(self, session, npc);
    }
}
