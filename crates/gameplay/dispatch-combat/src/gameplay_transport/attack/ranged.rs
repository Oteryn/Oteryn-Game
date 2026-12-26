//! RANGED-ATTACK-1: ranged facts and costs of the existing auto-attack owner.

use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::durability::spell_items_abi::SpellItemTransactionRequest;
use crate::foundation::{ExactActorRef, GameSessionId};
use crate::spell::cast::PlayerSpellState;
use std::sync::Arc;

#[derive(Debug, Clone)]
pub enum ShotImpact {
    Ordinary,
    Refused,
    Area(Vec<ExactActorRef>),
}

#[derive(Debug, Clone)]
pub struct PendingShot {
    pub actor: ExactActorRef,
    pub session: GameSessionId,
    pub fence: CurrentCharacterItemFence,
    pub before: PlayerSpellState,
    pub paid: PlayerSpellState,
    pub request: SpellItemTransactionRequest,
    pub impact: ShotImpact,
    /// The shooter's claim of [`ChannelAttackStates::claim_shot`] while the shot is being paid.
    pub in_flight: Option<Arc<()>>,
}

impl PendingShot {
    /// A shot that consumes no item has no durable payment.
    pub fn is_free(&self) -> bool {
        self.request.operations.is_empty()
    }
}
