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
        let scoped = self.resolve_runtime_view(admitted).await.ok()?;
        let owner = scoped.as_ref().unwrap_or(self);
        let native = owner.active_generation?.native_gameplay()?;
        let actor = admitted.runtime_actor?;
        let timed = &owner.states.timed_items;
        // The advisory read can wait on storage while other actors use their clocks.
        let (house_origin, revision, weights) = {
            let runtime = owner.runtime.lock().await;
            let house_origin = capacity_scope(&runtime, admitted)?;
            if owner.imbuement_fence_scope(&runtime, actor, fence).await? != house_origin.is_some()
            {
                return None;
            }
            let clocks = timed.imbuement_clocks();
            let clock = clocks.get(&fence.game_session_id);
            let weights = NativeItemWeights(native)
                .with_wheel(owner.premium_coordinator)
                .with_pending_imbuements(clock.and_then(|clock| clock.pending.as_ref()));
            (house_origin, clock.map(|clock| clock.revision), weights)
        };
        let (capacity, carried) = owner
            .root
            .read_inventory_capacity(owner.character, owner.holder, fence, house_origin, &weights)
            .await
            .ok()??;

        // Discard a read that overlapped a control or checkpoint transition.
        let runtime = owner.runtime.lock().await;
        if capacity_scope(&runtime, admitted)? != house_origin
            || owner.imbuement_fence_scope(&runtime, actor, fence).await? != house_origin.is_some()
        {
            return None;
        }
        let clocks = timed.imbuement_clocks();
        if clocks
            .get(&fence.game_session_id)
            .map(|clock| clock.revision)
            != revision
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
    let fence = admitted.item_fence?;
    let actor = admitted.runtime_actor?;
    if let Some(origin) = resident_origin(runtime, admitted) {
        let facts = runtime
            .house_player_control_facts(actor, admitted.game_session_id)
            .ok()?;
        return facts.control_loss.is_none().then_some(Some(origin));
    }
    let facts = runtime
        .player_control_facts(actor, admitted.game_session_id)
        .ok()?;
    if facts.control_loss.is_some() {
        return None;
    }
    let binding = runtime.binding();
    let lease = runtime
        .bound_attacker_lease(actor, admitted.game_session_id)
        .ok()?;
    (runtime.owner_fence().is_ok()
        && binding.world_id() == admitted.world_id
        && binding.runtime_scope() == fence.runtime_scope
        && binding.scope_generation() == fence.scope_ownership_generation
        && binding
            .channel_id()
            .is_none_or(|channel| channel == admitted.channel_id)
        && lease.character_id().as_bytes() == fence.character_id.as_bytes()
        && lease.generation() == fence.character_lease_generation)
        .then_some(None)
}
