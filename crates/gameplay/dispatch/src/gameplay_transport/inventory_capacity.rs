//! INVCAP-1: the own character's `Cap`, read through the session's current item fence with the
//! capacity and weights item moves check against.
use super::item_ref_admission::NativeItemWeights;
use super::{AdmissionRetryBudget, ComposedFreshAdmission, connection::AdmittedSession};
use oteryn_protocol_oteryn::inventory_capacity::{
    CAPABILITY_INVENTORY_CAPACITY_V1, InventoryCapacity,
};

impl ComposedFreshAdmission<'_, '_, '_> {
    /// The destination item fence identifies the House instance. Supply its origin
    /// Channel only for the actor that the live House currently holds.
    pub(super) async fn resident_origin(&self, admitted: AdmittedSession) -> Option<[u8; 16]> {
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

    pub(super) async fn observe_own_capacity(
        &self,
        admitted: AdmittedSession,
    ) -> Option<InventoryCapacity> {
        let (capacity, carried) = self.observe_own_carried(admitted).await?;
        InventoryCapacity::from_carried(capacity, carried)
    }

    /// The derived capacity and the carried weight before the wire saturates `free` at zero.
    pub(super) async fn observe_own_carried(
        &self,
        admitted: AdmittedSession,
    ) -> Option<(u64, u64)> {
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
        let actor = admitted.runtime_actor?;
        // Capacity can be the first Premium consumer at entry, especially when
        // the session's Wheel projection is deferred. Settle delivery before
        // the read-only transaction samples the live, account-keyed view.
        self.session_premium_gate(admitted.game_session_id).await;
        let timed = &self.states.timed_items;
        // The advisory read can wait on storage while other actors use their clocks.
        let (house, revision, weights) = {
            let (runtime, states) = self.runtime_with_spell_states().await;
            let house = Self::imbuement_fence_scope(&states, &runtime, actor, fence)?;
            let clocks = timed.imbuement_clocks();
            let clock = clocks.get(&fence.game_session_id);
            let weights = NativeItemWeights(native).for_pickup(self, fence.game_session_id);
            (house, clock.map(|clock| clock.revision), weights)
        };
        let house_origin = house.then(|| *admitted.channel_id.as_bytes());
        let (capacity, carried) = AdmissionRetryBudget::for_command(self.root)
            .retry_command_guard(async || {
                self.root
                    .read_inventory_capacity(
                        self.character,
                        self.holder,
                        fence,
                        house_origin,
                        &weights,
                    )
                    .await
            })
            .await
            .ok()??;
        let (runtime, states) = self.runtime_with_spell_states().await;
        if Self::imbuement_fence_scope(&states, &runtime, actor, fence)? != house {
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
        Some((capacity, carried))
    }
}
