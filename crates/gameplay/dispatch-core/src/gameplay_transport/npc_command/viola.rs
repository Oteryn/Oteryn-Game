//! Core part of `gameplay_transport::npc_command::viola`, moved unchanged from `oteryn-gameplay-dispatch-npc`.

use super::*;
use crate::foundation::CommandRef;

pub type Context = (u64, u64, String);

#[derive(Clone)]
pub enum Pending {
    Offer {
        context: Context,
        npc: EntityRef,
        fence: crate::durability::item_transfer::CurrentCharacterItemFence,
        opened: u64,
    },
    Commit {
        character: crate::domain::CharacterId,
        command: CommandRef,
        intent: NpcTalkIntent,
    },
}
