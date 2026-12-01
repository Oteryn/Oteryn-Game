use super::ChannelSpellStates;
use crate::foundation::{ChannelRuntimeV1, ExactActorRef, GameSessionId};
use oteryn_gameplay_dispatch_core::questcb_seam::QuestCallbackSpellState;

impl QuestCallbackSpellState for ChannelSpellStates {
    fn callback_spell_ready(
        &self,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        session: GameSessionId,
        connection_generation: u64,
    ) -> bool {
        !self.is_dead(actor)
            && self.spell_idle(runtime, actor, session)
            && self.current_cooldown_transport(actor, session, connection_generation)
    }
}
