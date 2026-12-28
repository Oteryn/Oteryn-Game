//! Core part of `gameplay_transport::inventory_capacity`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::connection::AdmittedSession;
use crate::gameplay_transport::AdmissionOwners;

impl AdmissionOwners<'_, '_, '_> {
    /// The destination item fence identifies the House instance. Supply its origin
    /// Channel only for the actor that the live House currently holds.
    pub async fn resident_origin(&self, admitted: AdmittedSession) -> Option<[u8; 16]> {
        let fence = admitted.item_fence?;
        if !matches!(
            fence.runtime_scope,
            crate::foundation::RuntimeScopeRefV1::Instance { .. }
        ) {
            return None;
        }
        let state = self
            .runtime
            .lock()
            .await
            .house_actor_state(admitted.runtime_actor?, admitted.game_session_id)
            .ok()?;
        (state.scope == fence.runtime_scope
            && state.generation == fence.scope_ownership_generation
            && state.lease.character_id().as_bytes() == fence.character_id.as_bytes()
            && state.lease.generation() == fence.character_lease_generation)
            .then_some(*admitted.channel_id.as_bytes())
    }
}
