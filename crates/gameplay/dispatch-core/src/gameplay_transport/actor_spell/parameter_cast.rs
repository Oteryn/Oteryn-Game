//! Core part of `gameplay_transport::actor_spell::parameter_cast`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::ChannelSpellStates;
use super::PlayerBatchPreflight;
use crate::durability::character_progression::CurrentCharacterGameplayFence;
use crate::durability::spell_items_abi::*;
use crate::foundation::ExactActorRef;
use crate::foundation::GameSessionId;
use crate::foundation::StagedSpellBatch;
use crate::spell::cast::PlayerSpellState;
use crate::spell::combat_batch::OwnerCombatBatch;
use crate::spell::mana_training::PreparedPlayerTraining;
use crate::spell::owned_cast_facts::OwnedCastFacts;
use oteryn_protocol_oteryn::actor_spell_v2::*;

#[derive(Debug)]
pub struct PreparedParameterCast {
    pub actor: ExactActorRef,
    pub session: GameSessionId,
    pub intent: ParameterSpellCastIntent,
    pub fence: CurrentCharacterGameplayFence,
    pub before: PlayerSpellState,
    pub position: crate::foundation::MovementPositionSnapshot,
    pub owned: OwnedCastFacts,
    pub batch: OwnerCombatBatch,
    pub definition: crate::durability::item_mint::TypedDefinitionRef,
    pub result: ParameterSpellCastResult,
    pub result_bytes: Vec<u8>,
    /// The paid installation; `None` for a result-only cast.
    pub installation: Option<ParameterInstallation>,
    pub relocation: Option<crate::foundation::QualifiedSpellRelocation>,
}

#[derive(Debug)]
pub struct ParameterInstallation {
    pub request: SpellItemTransactionRequest,
    pub training: PreparedPlayerTraining,
    pub paid: PlayerSpellState,
    pub physical: StagedSpellBatch,
    pub player: PlayerBatchPreflight,
}

impl ChannelSpellStates {
    pub fn has_pending_parameters(&self, actor: ExactActorRef, session: GameSessionId) -> bool {
        self.pending_parameters
            .iter()
            .any(|p| p.is_for(actor, session))
    }
}
