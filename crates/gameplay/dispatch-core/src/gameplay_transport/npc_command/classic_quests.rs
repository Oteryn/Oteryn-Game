//! Core part of `gameplay_transport::npc_command::classic_quests`, moved unchanged from `oteryn-gameplay-dispatch-npc`.

use super::*;
use crate::domain::CharacterId;
use crate::durability::quest_state::QuestTransitionRequest;
use oteryn_gameplay_quests::quest::classic_talk;

pub type Context = (u64, u64, String);

#[derive(Clone, PartialEq, Eq)]
pub struct Conversation {
    pub context: Context,
    pub actor: ExactActorRef,
    pub npc: EntityRef,
    pub topic: classic_talk::Topic,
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
