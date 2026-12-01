//! Current player facts borrowed by monster profile callbacks.

use oteryn_gameplay_entities::{ChannelRuntimeV1, ExactActorRef, GameSessionId};

pub trait BloodjawPlayerRead<Vocation> {
    fn is_dead(&self, actor: ExactActorRef) -> bool;

    fn current_vitals(
        &self,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> Option<(Vocation, u32, u32)>;
}
