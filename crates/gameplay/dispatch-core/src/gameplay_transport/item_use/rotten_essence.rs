//! Core part of `gameplay_transport::item_use::rotten_essence`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::*;
use crate::durability::quest_state::rotten_essence::RottenEssenceUse;

#[derive(Debug, Clone)]
pub struct PendingEssenceUse {
    pub actor: ExactActorRef,
    pub session: GameSessionId,
    pub fence: CurrentCharacterItemFence,
    pub native: [u8; 32],
    pub wire: [u8; 32],
    pub input: RottenEssenceUse,
    pub issued: std::sync::Arc<std::sync::OnceLock<()>>,
    pub definitive: std::sync::Arc<std::sync::OnceLock<UseDisposition>>,
}

pub fn current(runtime: &ChannelRuntimeV1, actor: ExactActorRef, command: UseCommand) -> bool {
    let Some(fence) = command.item_fence else {
        return false;
    };
    if let Ok(house) = runtime.house_actor_state(actor, command.game_session_id) {
        return house.scope == fence.runtime_scope
            && house.generation == fence.scope_ownership_generation
            && runtime
                .house_player_control_facts(actor, command.game_session_id)
                .is_ok_and(|facts| facts.control_loss.is_none());
    }
    runtime.owner_fence().is_ok()
        && runtime.binding().runtime_scope() == fence.runtime_scope
        && runtime.binding().scope_generation() == fence.scope_ownership_generation
        && runtime
            .player_control_facts(actor, command.game_session_id)
            .is_ok_and(|facts| facts.control_loss.is_none())
}
