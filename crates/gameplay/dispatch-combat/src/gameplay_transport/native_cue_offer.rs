//! Native map presentation negotiation; it grants no cast or map mutation authority.

use crate::gameplay_transport::host::{CombatHost, CombatOwner};
use oteryn_gameplay_dispatch_core::gameplay_transport::native_cue_offer::source_available;

pub fn current_actor_frame(
    runtime: &crate::foundation::ChannelRuntimeV1,
    actor: crate::foundation::ExactActorRef,
    session: crate::foundation::GameSessionId,
    native_source: bool,
) -> Option<bool> {
    runtime.owner_fence().ok()?;
    if runtime.house_actor_state(actor, session).is_ok() {
        runtime.house_player_control_facts(actor, session).ok()?;
        return Some(false);
    }
    runtime.player_control_facts(actor, session).ok()?;
    native_source.then_some(true)
}

impl<H: CombatHost> CombatOwner<'_, '_, '_, '_, H> {
    pub async fn current_actor_map_cue_frame(
        &self,
        actor: crate::foundation::ExactActorRef,
        session: crate::foundation::GameSessionId,
    ) -> Option<bool> {
        let runtime = self.runtime.lock().await;
        let room = self.effective_rooms().gate_wire_position();
        let native_source = self
            .active_generation
            .zip(room)
            .is_some_and(|(active, room)| source_available(active, room, runtime.content_pin()));
        // The cue basis must match the WORLD_SPATIAL frame (`WirePositionFrame`), which is
        // native only in a pinned activity source room; ordinary Bundle rooms stay legacy.
        let pinned = room.is_some_and(|room| room.pinned_activity_source_room().is_some());
        current_actor_frame(&runtime, actor, session, native_source).map(|native| native && pinned)
    }

    pub async fn native_map_cue_source_frame(&self) -> Option<bool> {
        let active = self.active_generation?;
        let room = self.effective_rooms().gate_wire_position()?;
        let runtime = self.runtime.lock().await;
        (runtime.owner_fence().is_ok() && source_available(active, room, runtime.content_pin()))
            .then_some(room.pinned_activity_source_room().is_some())
    }
}
