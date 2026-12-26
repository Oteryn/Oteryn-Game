//! Core part of `gameplay_transport::house_transfer`, moved unchanged from `oteryn-gameplay-dispatch`.

pub mod admission;
pub mod session_views;

use super::ConnectionIdentifiers;
use super::house_query::host::AdmittedSession;
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::foundation::RuntimeScopeRefV1;
use crate::gameplay_transport::AdmissionOwners;

/// Validate the live resident against the exact named-House handoff fence.
pub fn current_house_actor(
    runtime: &crate::foundation::ChannelRuntimeV1,
    actor: crate::foundation::ExactActorRef,
    session: crate::foundation::GameSessionId,
    fence: CurrentCharacterItemFence,
) -> bool {
    session == fence.game_session_id
        && runtime
            .house_actor_state(actor, session)
            .is_ok_and(|state| {
                state.scope == fence.runtime_scope
                    && state.generation == fence.scope_ownership_generation
                    && state.lease.character_id().as_bytes() == fence.character_id.as_bytes()
                    && state.lease.generation() == fence.character_lease_generation
            })
        && runtime
            .house_player_control_facts(actor, session)
            .is_ok_and(|facts| facts.control_loss.is_none())
}
