//! The boss lever fight that its content row describes (Crystal data/libs/functions/
//! boss_lever.lua and the fight's own creature scripts). One owner runs every such fight:
//! it keeps the fight's creatures, health marks and timers in the Channel and ends the
//! room on a win, on the time limit and when nobody living is left inside.
#[cfg(test)]
#[allow(unused_imports)]
use super::stage::{Cue, Player, Stage};
#[cfg(test)]
use super::*;
#[cfg(test)]
#[allow(unused_imports)]
use crate::foundation::{CommandRef, RewardDamageShare};
#[cfg(test)]
#[allow(unused_imports)]
use oteryn_gameplay_quests::quest::world_callbacks::Position;
#[cfg(test)]
#[allow(unused_imports)]
use oteryn_gameplay_quests::quest::world_callbacks::boss_room::{BossCharge, interned};

#[cfg(test)]
#[allow(unused_imports)]
use oteryn_gameplay_dispatch_core::gameplay_transport::encounter_phases::boss_room::{Feedback, swap};
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_core::gameplay_transport::encounter_phases::boss_room::LostItem;
#[cfg(test)]
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_core::gameplay_transport::encounter_phases::boss_room::{Aim, ChargeSource, DoorCall, ItemAnswer, ItemOffer, KillCharge};
#[cfg(test)]
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::encounter_phases::boss_room::RoomFight;

#[cfg(test)]
#[path = "boss_room_fights_tests.rs"]
mod fights_tests;
#[cfg(test)]
#[path = "boss_room_tests.rs"]
mod tests;
