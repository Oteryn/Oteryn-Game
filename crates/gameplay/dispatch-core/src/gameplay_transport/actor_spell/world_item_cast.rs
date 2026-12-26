//! Core part of `gameplay_transport::actor_spell::world_item_cast`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::ChannelSpellStates;
use super::PlayerBatchPreflight;
use super::SpellCastIntent;
use crate::durability::character_progression::CurrentCharacterGameplayFence;
use crate::durability::spell_items_abi::*;
use crate::foundation::ExactActorRef;
use crate::foundation::GameSessionId;
use crate::foundation::StagedSpellBatch;
use crate::spell::cast::PlayerSpellState;
use crate::spell::combat_batch::OwnerCombatBatch;
use crate::spell::mana_training::PreparedPlayerTraining;
use crate::spell::owned_cast_facts::OwnedCastFacts;

#[derive(Debug)]
pub struct PreparedWorldItemCast {
    pub actor: ExactActorRef,
    pub session: GameSessionId,
    pub intent: SpellCastIntent,
    pub fence: CurrentCharacterGameplayFence,
    pub before: PlayerSpellState,
    pub paid: PlayerSpellState,
    pub position: crate::foundation::MovementPositionSnapshot,
    pub owned: OwnedCastFacts,
    pub batch: OwnerCombatBatch,
    pub request: SpellItemTransactionRequest,
    pub training: PreparedPlayerTraining,
    pub physical: StagedSpellBatch,
    pub player: PlayerBatchPreflight,
    pub presentation: super::super::spell_presentations::PreparedPresentation,
    pub connection_trace: Option<[u8; 16]>,
}

impl ChannelSpellStates {
    pub fn has_pending_world_items(&self, actor: ExactActorRef, session: GameSessionId) -> bool {
        self.pending_world_items
            .iter()
            .any(|p| p.is_for(actor, session))
    }
}
