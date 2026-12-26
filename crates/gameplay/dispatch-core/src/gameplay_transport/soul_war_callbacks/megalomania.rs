//! Core part of `gameplay_transport::soul_war_callbacks::megalomania`, moved unchanged from `oteryn-gameplay-dispatch`.

pub mod phases;
pub mod sanity;
pub mod splinter;

use super::Digest;
use super::*;
use crate::durability::creature_source_items::MegalomaniaFloodCleanup;
use oteryn_gameplay_encounters::bosses::goshnars_megalomania::WhiteClock;
use oteryn_gameplay_entities::carrier::soul_war::SoulWarSpawnSource;
use std::sync::Arc;

pub const PURPLE: &str = "oteryn:creature.goshnar_s_megalomania_purple";

pub const ASPECT: &str = "oteryn:creature.aspect_of_power";

pub const FORMS: [&str; 3] = [
    PURPLE,
    "oteryn:creature.goshnar_s_megalomania_green",
    "oteryn:creature.goshnar_s_megalomania_blue",
];

#[derive(Debug)]
pub struct MegalomaniaCallbacks {
    pub boss: ExactActorRef,
    pub source: Arc<SoulWarSpawnSource>,
    pub white: WhiteClock,
    #[cfg(any(test, feature = "test-support"))]
    pub white_intervals: u64,
    pub last: Option<ThinkOccurrence>,
    pub revert_ms: Option<u64>,
    pub flood: Option<Flood>,
    pub phases: phases::Phases,
    pub last_form: oteryn_gameplay_encounters::bosses::goshnars_megalomania::Form,
}

#[derive(Debug)]
pub struct Flood {
    pub occurrence: ThinkOccurrence,
    pub cleanup: MegalomaniaFloodCleanup,
    pub stage: FloodStage,
}

#[derive(Debug, PartialEq, Eq)]
pub enum FloodStage {
    AwaitingCommit,
    WakeRequested,
    Ready,
}

impl MegalomaniaCallbacks {
    pub(super) fn pending_flood(&self) -> Option<&MegalomaniaFloodCleanup> {
        self.flood
            .as_ref()
            .filter(|flood| flood.stage == FloodStage::AwaitingCommit)
            .map(|flood| &flood.cleanup)
    }

    pub(super) fn acknowledge_flood(&mut self) -> Result<(), ()> {
        let flood = self
            .flood
            .as_mut()
            .filter(|flood| flood.stage == FloodStage::AwaitingCommit)
            .ok_or(())?;
        flood.stage = FloodStage::WakeRequested;
        Ok(())
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(super) fn flood_progress_for_test(&self) -> FloodProgress {
        FloodProgress {
            intervals: self.white_intervals,
            last: self.last,
            pending: self.flood.as_ref().map(|flood| {
                (
                    flood.occurrence,
                    match flood.stage {
                        FloodStage::AwaitingCommit => "awaiting_commit",
                        FloodStage::WakeRequested => "wake_requested",
                        FloodStage::Ready => "ready",
                    },
                )
            }),
            revert_ms: self.revert_ms,
        }
    }

    pub(super) fn take_flood_wake(&mut self) -> bool {
        let Some(flood) = self
            .flood
            .as_mut()
            .filter(|flood| flood.stage == FloodStage::WakeRequested)
        else {
            return false;
        };
        flood.stage = FloodStage::Ready;
        true
    }

    pub(super) fn initialize(
        runtime: &mut ChannelRuntimeV1,
        native: &NativeGameplayState,
        room: &QualifiedNativeEntryRoom,
        boss: ExactActorRef,
    ) -> Result<Self, ()> {
        use crate::content::bosses::activity_template::PinnedActivitySourceRoom as Role;
        if room.pinned_activity_source_room() != Some(Role::GoshnarsMegalomania)
            || !qualifies_source(runtime, native)
            || source_actor(runtime, native, boss).as_deref() != Some(PURPLE)
            || runtime
                .read_actor_position(boss)
                .map_err(|_| ())?
                .position()
                != (MovementLocalPosition {
                    x: 33710,
                    y: 31634,
                    floor: 14,
                })
            || runtime.content_pin().frame_binding_digest() != room.frame_binding().digest()
            || runtime.map_revision_digest() != room.map_revision_digest()
            || super::super::soul_war_scene::source_map(room)
                .and_then(|map| map.facts.movement_item_facts(409))
                .is_none()
        {
            return Err(());
        }
        // Crystal soul_war.lua:455-456 and boss_lever.lua:228-229:
        // the lever creates its literal Aspect with force=true at entry.
        runtime
            .spawn_soul_war_child(
                boss,
                ASPECT,
                MovementLocalPosition {
                    x: 33710,
                    y: 31635,
                    floor: 14,
                },
                |_, position| {
                    super::super::soul_war_scene::current_ground(room, position).map(|_| true)
                },
            )
            .map_err(|_| ())?;
        Ok(Self {
            boss,
            source: Arc::new(
                runtime
                    .qualify_soul_war_spawn_source(boss)
                    .map_err(|_| ())?,
            ),
            white: WhiteClock::default(),
            #[cfg(any(test, feature = "test-support"))]
            white_intervals: 0,
            last: None,
            revert_ms: None,
            flood: None,
            phases: phases::Phases::at_birth(),
            last_form: oteryn_gameplay_encounters::bosses::goshnars_megalomania::Form::Purple,
        })
    }
    pub fn next_due_ms(&self) -> Option<u64> {
        self.revert_ms
            .into_iter()
            .chain(self.phases.next_due_ms())
            .min()
    }
}
