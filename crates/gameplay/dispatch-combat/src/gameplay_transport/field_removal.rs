//! Retain a completed physical entry while its Ground retirement is uncertain.

use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::durability::spell_items_abi::SpellGroundTarget;

#[derive(Debug)]
pub struct PendingFieldRemoval {
    pub actor: crate::foundation::ExactActorRef,
    pub fence: CurrentCharacterItemFence,
    pub content: [u8; 32],
    pub target: SpellGroundTarget,
    pub item: [u8; 16],
    pub tool: Option<[u8; 16]>,
    pub command: Option<u64>,
    pub binding: Option<[u8; 32]>,
}
