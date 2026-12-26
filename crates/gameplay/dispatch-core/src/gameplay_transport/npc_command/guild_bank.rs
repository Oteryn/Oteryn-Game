//! Core part of `gameplay_transport::npc_command::guild_bank`, moved unchanged from `oteryn-gameplay-dispatch-npc`.

use super::*;
use crate::durability::item_transfer::CurrentCharacterItemFence;

#[derive(Clone, PartialEq, Eq)]
pub struct Context {
    pub fence: CurrentCharacterItemFence,
    pub npc: EntityRef,
    pub catalogue_revision: u64,
    pub conversation_generation: u64,
}

#[derive(Clone)]
pub struct Pending {
    pub context: Context,
    pub expires_at_ms: u64,
    pub step: Step,
}

#[derive(Clone)]
pub enum Step {
    Amount,
    Recipient(u64),
    Confirm(u64, String),
}
