//! Core part of `gameplay_transport::npc_command::grizzly`, moved unchanged from `oteryn-gameplay-dispatch-npc`.

use super::*;
use crate::domain::CharacterId;
use crate::durability::quest_state::QuestCause;
use oteryn_gameplay_quests::quest::grizzly_adams::GrizzlyAction;

pub type Context = (u64, u64, String);

#[derive(Clone, Default)]
pub struct Conversation {
    pub context: Option<Context>,
    pub topic: Topic,
    pub pending: Option<Pending>,
    /// No entitlement was left at the last delivery. Only this conversation earns one, so a
    /// talk without a new action has nothing to read.
    pub reward_settled: bool,
}

#[derive(Default, Clone, Debug, PartialEq, Eq)]
pub enum Topic {
    #[default]
    None,
    Start(u8),
    CancelMenu,
    Cancel(u8),
    BossMenu,
}

#[derive(Clone)]
pub struct Pending {
    pub character: CharacterId,
    pub cause: QuestCause,
    pub actions: Vec<GrizzlyAction>,
    pub intent: NpcTalkIntent,
    pub reply: String,
    pub context: Context,
}
