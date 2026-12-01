//! Dispatch-owned player state used by attack skill training.

use crate::{ExactActorRef, GameSessionId};
use oteryn_gameplay_entities::ChannelRuntimeV1;

/// Access to the current player's training state through its session owner.
pub trait AttackTrainingState<Player> {
    fn training_state_mut(
        &mut self,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> Option<&mut Player>;
}
