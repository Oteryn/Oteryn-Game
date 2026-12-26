//! Core part of `gameplay_transport::npc_command::marriage`, moved unchanged from `oteryn-gameplay-dispatch-npc`.

use super::*;

#[derive(Clone, Copy)]
pub enum Prompt {
    Marry,
    Name,
    Celebrate,
    Begin,
    Cancel,
    Divorce,
}

#[derive(Clone)]
pub struct Pending {
    pub prompt: Prompt,
    pub context: (u64, u64, String),
    pub npc: EntityRef,
    pub fence: crate::durability::item_transfer::CurrentCharacterItemFence,
    pub node: ([u8; 16], u64),
    pub opened: u64,
}
