//! INVCAP-1: the own character's `Cap`, read through the session's current item fence with the
//! capacity and weights item moves check against.
use super::item_ref_admission::NativeItemWeights;
use super::{ComposedFreshAdmission, connection::AdmittedSession};
use crate::foundation::{ChannelRuntimeV1, RuntimeScopeRefV1};
use oteryn_protocol_oteryn::inventory_capacity::{
    CAPABILITY_INVENTORY_CAPACITY_V1, InventoryCapacity,
};

impl ComposedFreshAdmission<'_, '_, '_> {
    /// The destination item fence identifies the House instance. Supply its origin
    /// Channel only for the actor that the live House currently holds.
    pub(super) async fn resident_origin(&self, admitted: AdmittedSession) -> Option<[u8; 16]> {
        resident_origin(&*self.runtime.lock().await, admitted)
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
        let house_origin = capacity_scope(&*self.runtime.lock().await, admitted)?;
        let (weights, checkpoint) = {
            let clocks = self.states.timed_items.imbuements.lock().await;
            let clock = clocks.get(&fence.game_session_id);
            let weights = NativeItemWeights(native)
                .with_wheel(self.premium_coordinator)
                .with_pending_imbuements(clock.and_then(|clock| clock.pending.as_ref()));
            (weights, clock.map(|clock| clock.checkpoint_version()))
        };
        let (capacity, carried) = self
            .root
            .read_inventory_capacity(self.character, self.holder, fence, house_origin, &weights)
            .await
            .ok()??;

        // Discard a read that overlapped a control or checkpoint transition.
        let runtime = self.runtime.lock().await;
        let clocks = self.states.timed_items.imbuements.lock().await;
        if capacity_scope(&runtime, admitted)? != house_origin
            || clocks
                .get(&fence.game_session_id)
                .map(|clock| clock.checkpoint_version())
                != checkpoint
        {
            return None;
        }
        InventoryCapacity::from_carried(capacity, carried)
    }
}

fn resident_origin(runtime: &ChannelRuntimeV1, admitted: AdmittedSession) -> Option<[u8; 16]> {
    let fence = admitted.item_fence?;
    if !matches!(fence.runtime_scope, RuntimeScopeRefV1::Instance { .. }) {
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

fn capacity_scope(
    runtime: &ChannelRuntimeV1,
    admitted: AdmittedSession,
) -> Option<Option<[u8; 16]>> {
    match admitted.item_fence?.runtime_scope {
        RuntimeScopeRefV1::Instance { .. } => {
            let facts = runtime
                .player_control_facts(admitted.runtime_actor?, admitted.game_session_id)
                .ok()?;
            if facts.control_loss.is_some() {
                return None;
            }
            resident_origin(runtime, admitted).map(Some)
        }
        _ => super::battle_instinct_status::actor_is_current(runtime, admitted).then_some(None),
    }
}
