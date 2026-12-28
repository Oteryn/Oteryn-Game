//! One phase registry on the existing encounter, native death queue and quest writer.
use super::actor_spell::ChannelSpellStates;
#[cfg(test)]
use crate::foundation::MovementLocalPosition;
#[cfg(test)]
use crate::foundation::{CarrierError, GameSessionId};
use crate::foundation::{ChannelRuntimeV1, ExactActorRef};
#[cfg(test)]
use oteryn_gameplay_quests::quest::world_callbacks::{Encounter, EncounterPhase};

mod boss_room;
pub(super) use boss_room::LostItem;
#[cfg(test)]
pub(super) use boss_room::{ChargeSource, DoorCall, KillCharge};
mod crackler_vortex;
mod grave_danger;
mod shared_deaths;
mod stage;

mod open_rooms;
mod timed;
#[cfg(test)]
use oteryn_gameplay_dispatch_core::gameplay_transport::encounter_phases::opposed_forces;

pub(super) mod sequence;

#[path = "encounter_phases_room_deaths.rs"]
mod room_deaths;

#[cfg(test)]
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::encounter_phases::Registry;
#[cfg(test)]
#[allow(unused_imports)]
use oteryn_gameplay_dispatch_core::gameplay_transport::encounter_phases::eject;
#[cfg(test)]
pub(super) use oteryn_gameplay_dispatch_quests::gameplay_transport::encounter_phases::{
    tick, tick_linked_waves,
};
