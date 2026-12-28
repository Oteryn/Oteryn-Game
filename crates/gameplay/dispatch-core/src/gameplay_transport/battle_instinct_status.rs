//! Core part of `gameplay_transport::battle_instinct_status`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::connection::AdmittedSession;
use crate::foundation::ChannelRuntimeV1;

pub fn actor_is_current(runtime: &ChannelRuntimeV1, admitted: AdmittedSession) -> bool {
    let (Some(actor), Some(fence)) = (admitted.runtime_actor, admitted.item_fence) else {
        return false;
    };
    let binding = runtime.binding();
    fence.game_session_id == admitted.game_session_id
        && fence.connection_generation.get() == admitted.continuity.connection_generation
        && binding.world_id() == admitted.world_id
        && binding.channel_id() == Some(admitted.channel_id)
        && binding.runtime_scope() == fence.runtime_scope
        && binding.scope_generation() == fence.scope_ownership_generation
        && runtime.owner_fence().is_ok()
        && runtime
            .player_control_facts(actor, admitted.game_session_id)
            .is_ok_and(|facts| facts.control_loss.is_none())
        && runtime
            .bound_attacker_lease(actor, admitted.game_session_id)
            .is_ok_and(|lease| {
                lease.character_id().as_bytes() == fence.character_id.as_bytes()
                    && lease.generation() == fence.character_lease_generation
            })
}
