//! One phase registry on the existing encounter, native death queue and quest writer.
use super::actor_spell::ChannelSpellStates;
#[cfg(test)]
use crate::foundation::MovementLocalPosition;
use crate::foundation::{CarrierError, ChannelRuntimeV1, ExactActorRef, GameSessionId};
#[cfg(test)]
use oteryn_gameplay_quests::quest::world_callbacks::{Encounter, EncounterPhase};

mod boss_room;
pub(super) use boss_room::{
    Aim, ChargeSource, DoorCall, ItemAnswer, ItemOffer, KillCharge, LostItem,
};
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::encounter_phases::{
    PaidEffect, PaidUse,
};
mod crackler_vortex;
mod grave_danger;
mod shared_deaths;
mod stage;
pub(super) use stage::base_vocation;

use oteryn_gameplay_dispatch_core::gameplay_transport::encounter_phases::waves;

mod open_rooms;
mod timed;
pub(super) use open_rooms::{OpenStart, open_room};
#[cfg(test)]
use oteryn_gameplay_dispatch_core::gameplay_transport::encounter_phases::opposed_forces;

pub(super) mod sequence;
pub(super) use grave_danger::use_relic;

#[path = "encounter_phases_room_deaths.rs"]
mod room_deaths;

#[cfg(test)]
#[allow(unused_imports)]
use oteryn_gameplay_dispatch_core::gameplay_transport::encounter_phases::eject;
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::encounter_phases::{
    ActivePhase, Registry, placement,
};
pub(super) use oteryn_gameplay_dispatch_quests::gameplay_transport::encounter_phases::{
    apply_wave_curses, bind, dispatch_shard_explosions, room_action, tick, tick_due_fire,
    tick_linked_waves,
};
