//! Core part of `gameplay_transport::actor_spell::parameter_cast`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::ChannelSpellStates;
use super::PlayerBatchPreflight;
use crate::durability::character_progression::CurrentCharacterGameplayFence;
use crate::durability::spell_items_abi::*;
use crate::foundation::ChannelRuntimeV1;
use crate::foundation::ExactActorRef;
use crate::foundation::GameSessionId;
use crate::foundation::StagedSpellBatch;
use crate::spell::cast::PlayerSpellState;
use crate::spell::combat_batch::OwnerCombatBatch;
use crate::spell::mana_training::PreparedPlayerTraining;
use crate::spell::owned_cast_facts::OwnedCastFacts;
use oteryn_protocol_oteryn::actor_spell_v2::*;
use tokio::sync::MutexGuard;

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

impl super::super::AdmissionOwners<'_, '_, '_> {
    pub async fn lock_spell_cast_owners(
        &self,
        needs_objects: bool,
    ) -> (
        MutexGuard<'_, ChannelRuntimeV1>,
        MutexGuard<'_, ChannelSpellStates>,
        Option<MutexGuard<'_, crate::world_runtime::LocalObjectRuntime>>,
    ) {
        loop {
            let runtime = self.runtime.lock().await;
            let Ok(states) = self.states.spell_states.try_lock() else {
                drop(runtime);
                drop(self.states.spell_states.lock().await);
                continue;
            };
            if !needs_objects {
                return (runtime, states, None);
            }
            if let Ok(objects) = self.door.try_lock() {
                return (runtime, states, Some(objects));
            }
            // Preserve the owner lock order while waiting outside the Channel turn.
            drop(states);
            drop(runtime);
            drop(self.door.lock().await);
        }
    }
}
