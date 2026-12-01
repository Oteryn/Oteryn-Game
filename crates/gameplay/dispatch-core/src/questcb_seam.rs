//! Spell-state checks required by quest callback admission.

use oteryn_gameplay_entities::{ChannelRuntimeV1, ExactActorRef, GameSessionId};

pub trait QuestCallbackSpellState {
    fn callback_spell_ready(
        &self,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        session: GameSessionId,
        connection_generation: u64,
    ) -> bool;
}
