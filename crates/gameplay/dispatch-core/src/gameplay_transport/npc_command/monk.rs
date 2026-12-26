//! Core part of `gameplay_transport::npc_command::monk`, moved unchanged from `oteryn-gameplay-dispatch-npc`.

use super::*;
use crate::domain::CharacterId;
use crate::durability::quest_state::QuestTransitionRequest;

#[derive(Clone)]
pub struct Pending {
    pub character: CharacterId,
    pub request: QuestTransitionRequest,
    pub intent: NpcTalkIntent,
    pub reply: String,
}
