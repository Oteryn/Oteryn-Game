//! Core part of `gameplay_transport::npc_command::threatened_dreams`, moved unchanged from `oteryn-gameplay-dispatch-npc`.

use super::*;
use crate::domain::CharacterId;
use crate::durability::quest_state::QuestTransitionRequest;
use oteryn_gameplay_quests::quest::threatened_dreams as quest;

pub type Context = (u64, u64, String);

#[cfg(any(test, feature = "test-support"))]
pub static INTERRUPT_AFTER_COMMIT: std::sync::Mutex<Option<(GameSessionId, u64)>> =
    std::sync::Mutex::new(None);

#[cfg(any(test, feature = "test-support"))]
impl NpcConversations {
    /// Drop only the acknowledgement of this test's exact completed command.
    /// Production retains the same Pending on an actual unavailable result.
    pub fn fixture_interrupt_threatened_commit(
        &self,
        session: GameSessionId,
        command: u64,
    ) -> Result<(), String> {
        let mut expected = INTERRUPT_AFTER_COMMIT.lock().map_err(|_| "fault lock")?;
        if command == 0 || expected.is_some() {
            return Err("fault already armed or invalid command".into());
        }
        *expected = Some((session, command));
        Ok(())
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct Conversation {
    pub context: Context,
    pub actor: ExactActorRef,
    pub npc: EntityRef,
    pub topic: quest::Topic,
}

#[derive(Clone)]
pub enum Pending {
    Topic(Conversation),
    Commit {
        character: CharacterId,
        request: QuestTransitionRequest,
        intent: NpcTalkIntent,
        reply: Vec<String>,
        next: Option<Conversation>,
    },
}
