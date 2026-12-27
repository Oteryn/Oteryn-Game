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
        let scoped = self.resolve_runtime_view(admitted).await.ok()?;
        let owner = scoped.as_ref().unwrap_or(self);
        let native = owner.active_generation?.native_gameplay()?;
        let actor = admitted.runtime_actor?;
        // Capacity can be the first Premium consumer at entry, especially when
        // the session's Wheel projection is deferred. Settle delivery before
        // the read-only transaction samples the live, account-keyed view.
        owner.session_premium_gate(admitted.game_session_id).await;
        let timed = &owner.states.timed_items;
        // Checkpointing permits reconnect grace. A live capacity observation does not.
        let live_scope =
            |runtime: &crate::foundation::ChannelRuntimeV1,
             states: &super::actor_spell::ChannelSpellStates| {
                let house = Self::imbuement_fence_scope(states, runtime, actor, fence)?;
                let control = if house {
                    runtime.house_player_control_facts(actor, fence.game_session_id)
                } else {
                    runtime.player_control_facts(actor, fence.game_session_id)
                }
                .ok()?;
                control.control_loss.is_none().then_some(house)
            };
        // The advisory read can wait on storage while other actors use their clocks.
        let (house, revision, weights) = {
            let (runtime, states) = owner.runtime_with_spell_states().await;
            let house = live_scope(&runtime, &states)?;
            let clocks = timed.imbuement_clocks();
            let clock = clocks.get(&fence.game_session_id);
            let weights = NativeItemWeights(native).for_pickup(owner, fence.game_session_id);
            (house, clock.map(|clock| clock.revision), weights)
        };
        let house_origin = house.then(|| *admitted.channel_id.as_bytes());
        let budget = AdmissionRetryBudget::for_command(owner.root);
        // Each attempt waits for its turn at the holder. The wait ends one backoff before the
        // budget does, so a last attempt cannot hold the connection past it.
        let turns_end = budget
            .deadline
            .checked_sub(budget.backoff)
            .unwrap_or(budget.deadline);
        let (capacity, carried) = budget
            .retry_command_guard(async || {
                crate::durability::with_holder_deadline(
                    turns_end,
                    owner.root.read_inventory_capacity(
                        owner.character,
                        owner.holder,
                        fence,
                        house_origin,
                        &weights,
                    ),
                )
                .await
            })
            .await
            .ok()??;
        let (runtime, states) = owner.runtime_with_spell_states().await;
        if live_scope(&runtime, &states)? != house {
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
