//! Core part of `gameplay_transport::npc_command::benevola`, moved unchanged from `oteryn-gameplay-dispatch-npc`.

#[cfg(any(test, feature = "test-support"))]
use super::*;
use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::durability::world_event::changes::counters::benevola::BenevolaHandover;
use crate::durability::world_event::changes::counters::benevola::BenevolaSource;

#[derive(Clone)]
pub struct Pending {
    pub source: BenevolaSource,
    pub fence: CurrentCharacterItemFence,
    pub opened: u64,
    pub retained: Option<BenevolaHandover>,
}

#[cfg(any(test, feature = "test-support"))]
impl NpcConversations {
    /// Fault injection retains exactly the original invocation after an ambiguous acknowledgement.
    pub fn retain_benevola_for_test(
        &self,
        fence: CurrentCharacterItemFence,
        handover: BenevolaHandover,
    ) {
        let session = handover.command.game_session_id();
        if let Ok(mut sessions) = self.sessions.lock() {
            sessions.entry(session).or_default().benevola = Some(Pending {
                source: handover.source.clone(),
                fence,
                opened: 0,
                retained: Some(handover),
            });
        }
    }
}
