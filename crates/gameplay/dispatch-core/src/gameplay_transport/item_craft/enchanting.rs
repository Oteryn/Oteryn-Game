//! I19 use-with adapter. The craft receipt, resource save and live successor share one window.

use crate::durability::item_craft::ItemCraftRequest;
use crate::foundation::{ExactActorRef, GameSessionId};
use crate::spell::cast::PlayerSpellState;

#[derive(Debug)]
pub struct PendingEnchanting {
    pub actor: ExactActorRef,
    pub session: GameSessionId,
    pub fence: crate::durability::item_transfer::CurrentCharacterItemFence,
    pub request: ItemCraftRequest,
    pub before: PlayerSpellState,
    pub after: PlayerSpellState,
}
