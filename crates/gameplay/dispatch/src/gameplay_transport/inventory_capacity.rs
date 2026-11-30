//! INVCAP-1: the own character's `Cap`, read through the session's current item fence with the
//! capacity and weights item moves check against.
use super::item_ref_admission::NativeItemWeights;
use super::{ComposedFreshAdmission, connection::AdmittedSession};
use oteryn_protocol_oteryn::inventory_capacity::{
    CAPABILITY_INVENTORY_CAPACITY_V1, InventoryCapacity,
};

impl ComposedFreshAdmission<'_, '_, '_> {
    /// The destination item fence identifies the House instance. Supply its origin
    /// Channel only for the actor that the live House currently holds.
    pub(super) async fn resident_origin(&self, admitted: AdmittedSession) -> Option<[u8; 16]> {
        if !matches!(
            admitted.item_fence?.runtime_scope,
            crate::foundation::RuntimeScopeRefV1::Instance { .. }
        ) {
            return None;
        }
        let runtime = self.runtime.lock().await;
        self.resident_origin_in_runtime(admitted, &runtime)
    }

    fn resident_origin_in_runtime(
        &self,
        admitted: AdmittedSession,
        runtime: &crate::foundation::ChannelRuntimeV1,
    ) -> Option<[u8; 16]> {
        let fence = admitted.item_fence?;
        if !matches!(
            fence.runtime_scope,
            crate::foundation::RuntimeScopeRefV1::Instance { .. }
        ) {
            return None;
        }
        let state = runtime
            .house_actor_state(admitted.runtime_actor?, admitted.game_session_id)
            .ok()?;
        (state.scope == fence.runtime_scope
            && state.generation == fence.scope_ownership_generation
            && state.lease.character_id().as_bytes() == fence.character_id.as_bytes()
            && state.lease.generation() == fence.character_lease_generation)
            .then_some(*admitted.channel_id.as_bytes())
    }

    pub(super) async fn observe_own_capacity(
        &self,
        admitted: AdmittedSession,
    ) -> Option<InventoryCapacity> {
        if !admitted
            .continuity
            .selected_capabilities
            .contains(CAPABILITY_INVENTORY_CAPACITY_V1)
        {
            return None;
        }
        let fence = admitted.item_fence?;
        if fence.game_session_id != admitted.game_session_id
            || fence.connection_generation.get() != admitted.continuity.connection_generation
        {
            return None;
        }
        let native = self.active_generation?.native_gameplay()?;
        let house_origin = self.resident_origin(admitted).await;
        let sessions = [fence.game_session_id];
        let weights = NativeItemWeights(native)
            .for_capacity(self, &sessions)
            .await;
        let (capacity, carried) = self
            .root
            .read_inventory_capacity(self.character, self.holder, fence, house_origin, &weights)
            .await
            .ok()??;
        // The refresh is advisory. A changed checkpoint or actor scope makes this
        // sample stale, so the next refresh will take a new sample.
        let runtime = self.runtime.lock().await;
        if weights.suspended_imbuements() != self.suspended_capacity_imbuements(&sessions).await {
            return None;
        }
        if house_origin.is_some() {
            if self.resident_origin_in_runtime(admitted, &runtime) != house_origin {
                return None;
            }
        } else if runtime.owner_fence().is_err()
            || runtime.binding().runtime_scope() != fence.runtime_scope
            || runtime.binding().scope_generation() != fence.scope_ownership_generation
            || runtime
                .player_control_facts(admitted.runtime_actor?, admitted.game_session_id)
                .is_err()
        {
            return None;
        }
        InventoryCapacity::from_carried(capacity, carried)
    }
}
