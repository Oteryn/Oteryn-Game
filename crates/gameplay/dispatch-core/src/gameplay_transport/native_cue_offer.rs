//! Native map presentation negotiation; it grants no cast or map mutation authority.

use crate::content::{ActiveGeneration, QualifiedNativeEntryRoom};
use crate::foundation::ChannelContentPin;
use crate::gameplay_transport::capabilities::OfferedCapability;

pub fn source_available(
    active: &ActiveGeneration,
    room: &QualifiedNativeEntryRoom,
    pin: &ChannelContentPin,
) -> bool {
    matches!(
        room.movement_cells().index(),
        crate::content::native_cell_lookup::NativeMovementCollisionIndex::Bundle(_)
    ) && active
        .native_gameplay()
        .is_some_and(|native| native.source_digest() == pin.server_artifact_digest())
        && active.identity().world_id() == pin.world_id()
        && active.activation_sequence() == pin.activation_sequence()
        && active.identity().server_artifact_digest() == pin.server_artifact_digest()
        && active.identity().client_artifact_digest() == pin.client_artifact_digest()
        && room.frame_binding().digest() == pin.frame_binding_digest()
        && room.map_revision_digest() == pin.map_revision_digest()
}

pub fn offered(base: &[OfferedCapability], source_available: bool) -> Vec<OfferedCapability> {
    use oteryn_protocol_oteryn::presentation::CAPABILITY_ACTOR_COOLDOWN_DELTAS_V1;
    use oteryn_protocol_oteryn::presentation::CAPABILITY_ACTOR_COOLDOWN_DELTAS_V1_REQUIRES;
    use oteryn_protocol_oteryn::presentation::CAPABILITY_PRESENTATION_V1;
    use oteryn_protocol_oteryn::presentation::CAPABILITY_PRESENTATION_V1_REQUIRES;
    let mut result = base.to_vec();
    if source_available
        && !result
            .iter()
            .any(|offer| offer.id == CAPABILITY_PRESENTATION_V1)
    {
        let at = result.partition_point(|offer| offer.id < CAPABILITY_PRESENTATION_V1);
        result.insert(
            at,
            OfferedCapability {
                id: CAPABILITY_PRESENTATION_V1,
                requires: &CAPABILITY_PRESENTATION_V1_REQUIRES,
            },
        );
    }
    if source_available
        && result.iter().any(|offer| offer.id == 30)
        && !result.iter().any(|offer| {
            offer.id == oteryn_protocol_oteryn::native_map_cues::CAPABILITY_NATIVE_MAP_CUES_V1
        })
    {
        use oteryn_protocol_oteryn::native_map_cues::CAPABILITY_NATIVE_MAP_CUES_V1;
        use oteryn_protocol_oteryn::native_map_cues::CAPABILITY_NATIVE_MAP_CUES_V1_REQUIRES;
        let at = result.partition_point(|offer| offer.id < CAPABILITY_NATIVE_MAP_CUES_V1);
        result.insert(
            at,
            OfferedCapability {
                id: CAPABILITY_NATIVE_MAP_CUES_V1,
                requires: &CAPABILITY_NATIVE_MAP_CUES_V1_REQUIRES,
            },
        );
    }
    if source_available
        && !result
            .iter()
            .any(|offer| offer.id == CAPABILITY_ACTOR_COOLDOWN_DELTAS_V1)
    {
        let at = result.partition_point(|offer| offer.id < CAPABILITY_ACTOR_COOLDOWN_DELTAS_V1);
        result.insert(
            at,
            OfferedCapability {
                id: CAPABILITY_ACTOR_COOLDOWN_DELTAS_V1,
                requires: &CAPABILITY_ACTOR_COOLDOWN_DELTAS_V1_REQUIRES,
            },
        );
    }
    {
        use oteryn_protocol_oteryn::presentation::CAPABILITY_PERFECT_SHOT_PRESENTATION_V1;
        if source_available
            && !result
                .iter()
                .any(|offer| offer.id == CAPABILITY_PERFECT_SHOT_PRESENTATION_V1)
        {
            let at =
                result.partition_point(|offer| offer.id < CAPABILITY_PERFECT_SHOT_PRESENTATION_V1);
            result.insert(
                at,
                OfferedCapability {
                    id: CAPABILITY_PERFECT_SHOT_PRESENTATION_V1,
                    requires: &[CAPABILITY_PRESENTATION_V1],
                },
            );
        }
    }
    result
}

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

impl super::AdmissionOwners<'_, '_, '_> {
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
