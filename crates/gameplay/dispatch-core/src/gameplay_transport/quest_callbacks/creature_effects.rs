//! Core part of `gameplay_transport::quest_callbacks::creature_effects`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::*;
use crate::durability::item_transfer::CurrentCharacterItemFence;
use oteryn_gameplay_quests::quest::reward_callbacks::TemporaryCreature;

pub struct TemporaryActor {
    pub scope: (
        crate::foundation::RuntimeScopeRefV1,
        crate::foundation::ScopeOwnershipGeneration,
    ),
    pub state: TemporaryActorState,
    pub expires_at: u64,
}

pub enum TemporaryActorState {
    Pending {
        actor: ExactActorRef,
        command: CommandRef,
        fence: CurrentCharacterItemFence,
        effect: TemporaryCreature,
    },
    Spawned(ExactActorRef),
}

impl TemporaryActor {
    pub fn matches_command(&self, command: CommandRef) -> bool {
        matches!(self.state, TemporaryActorState::Pending { command: pending, .. } if pending == command)
    }
}
