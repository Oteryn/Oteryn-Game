//! Read access to the chat-owned NPC conversation for service admission.

use oteryn_gameplay_entities::{ExactActorRef, GameSessionId};
use oteryn_gameplay_npc::npc_talk::NpcTalkBook;

pub trait NpcConversationView {
    fn engaged(&self, session: GameSessionId) -> Option<ExactActorRef>;
    fn npc_talk(&self) -> Option<&NpcTalkBook>;
    fn npc_conversation_generation(&self, session: GameSessionId) -> Option<u64>;
}
