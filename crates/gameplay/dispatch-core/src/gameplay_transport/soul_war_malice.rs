//! Core part of `gameplay_transport::soul_war_malice`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::soul_war_callbacks as shared;
use super::soul_war_scene as scene;
use crate::content::QualifiedNativeEntryRoom;
use crate::content::bosses::activity_template::PinnedActivitySourceRoom;
use crate::content::native_gameplay::NativeGameplayState;
use crate::content::native_soul_war_callbacks::realm;
use crate::foundation::ChannelRuntimeV1;
use crate::foundation::ExactActorRef;
use crate::foundation::MovementLocalPosition;
use oteryn_gameplay_encounters::bosses::goshnars_malice::MaliceRoom;
use oteryn_gameplay_encounters::bosses::rotten_blood::RoomPosition;
use oteryn_gameplay_entities::carrier::soul_war::SoulWarSpawnSource;
use std::sync::Arc;

pub fn center() -> RoomPosition {
    let (x, y, floor) = shared::SOUL_ROOMS.malice_center;
    RoomPosition { x, y, floor }
}

#[derive(Debug)]
pub struct MaliceCallbacks {
    pub boss: ExactActorRef,
    // Immutable continuation provenance. Every use separately proves live scope authority.
    pub source: Arc<SoulWarSpawnSource>,
    pub clock: MaliceRoom,
}

impl MaliceCallbacks {
    pub fn initialize(
        runtime: &mut ChannelRuntimeV1,
        native: &NativeGameplayState,
        room: &QualifiedNativeEntryRoom,
        boss: ExactActorRef,
        now_us: u64,
    ) -> Result<Self, ()> {
        if room.pinned_activity_source_room() != Some(PinnedActivitySourceRoom::GoshnarsMalice)
            || !shared::qualifies_source(runtime, native)
            || shared::source_actor(runtime, native, boss).as_deref() != Some(realm::MALICE)
            || runtime.content_pin().frame_binding_digest() != room.frame_binding().digest()
            || runtime.map_revision_digest() != room.map_revision_digest()
            || !runtime.read_actor_position(boss).is_ok_and(|at| {
                at.position()
                    == MovementLocalPosition {
                        x: center().x,
                        y: center().y,
                        floor: center().floor,
                    }
            })
            || scene::source_map(room)
                .and_then(|map| map.facts.movement_item_facts(shared::SOUL_ROOMS.white))
                .is_none()
        {
            return Err(());
        }
        Ok(Self {
            boss,
            source: Arc::new(
                runtime
                    .qualify_soul_war_spawn_source(boss)
                    .map_err(|_| ())?,
            ),
            clock: MaliceRoom::at_birth(now_us / 1_000),
        })
    }
    pub fn committed_entry(&mut self, now_us: u64, elapsed_ms: u64) {
        self.clock
            .lever_pulled_with_elapsed(now_us / 1_000, elapsed_ms);
    }
    pub fn next_due_ms(&self) -> Option<u64> {
        self.clock.next_due_ms()
    }
}
