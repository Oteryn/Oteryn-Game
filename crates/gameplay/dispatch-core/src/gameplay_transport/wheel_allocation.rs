//! Core part of `gameplay_transport::wheel_allocation`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::task_board::host::AdmissionOwners;
use super::task_board::host::AdmittedSession;
use oteryn_gameplay_progression::wheel::WheelRefusal;
use oteryn_protocol_oteryn::refusal_detail::RefusalDetail;

/// The outcome of one fenced Wheel write: a rule refusal or a commit is a reply; anything
/// else ends the request without one.
pub enum FencedWheelChange {
    Done(Option<WheelRefusal>),
    RecordedRefusal(Vec<u8>, WheelRefusal),
    Rejected(RefusalDetail),
    Unavailable,
}

impl AdmissionOwners<'_, '_, '_> {
    /// The admitted Character's current item fence when the actor may use the Wheel now: the
    /// session generation, runtime binding, lease and (for a change) the spell lane and vitals.
    pub async fn wheel_change_gate(
        &self,
        admitted: AdmittedSession,
        change: bool,
    ) -> Result<crate::durability::item_transfer::CurrentCharacterItemFence, RefusalDetail> {
        let item_fence = admitted.item_fence.ok_or(RefusalDetail::AuthorityChanged)?;
        let actor = admitted
            .runtime_actor
            .ok_or(RefusalDetail::AuthorityChanged)?;
        let runtime = self.runtime.lock().await;
        let binding = runtime.binding();
        if item_fence.game_session_id != admitted.game_session_id
            || item_fence.connection_generation.get() != admitted.continuity.connection_generation
            || admitted.world_id != binding.world_id()
            || Some(admitted.channel_id) != binding.channel_id()
            || item_fence.runtime_scope != binding.runtime_scope()
            || item_fence.scope_ownership_generation != binding.scope_generation()
            || runtime.owner_fence().is_err()
            || !runtime
                .player_control_facts(actor, admitted.game_session_id)
                .is_ok_and(|facts| facts.control_loss.is_none())
            || !runtime
                .bound_attacker_lease(actor, admitted.game_session_id)
                .is_ok_and(|lease| {
                    lease.character_id().as_bytes() == item_fence.character_id.as_bytes()
                        && lease.generation() == item_fence.character_lease_generation
                })
        {
            return Err(RefusalDetail::AuthorityChanged);
        }
        let states = self.states.spell_states.lock().await;
        if change {
            if runtime.assert_actor_spell_unreserved(actor).is_err()
                || states.has_pending_spell_commit(actor, admitted.game_session_id)
            {
                return Err(RefusalDetail::Busy);
            }
            if states
                .get(&runtime, actor, admitted.game_session_id)
                .is_none_or(|state| state.health == 0)
            {
                return Err(RefusalDetail::AuthorityChanged);
            }
        }
        Ok(item_fence)
    }
}
