//! The first Phosphorus encounter reacts to actual Rival deaths on the five native pedestals.
use super::*;
mod hazards;
use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::phosphorus::rematches;

pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::phosphorus::Trial;
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_quests::gameplay_transport::quest_callbacks::phosphorus::{next_due, note_death};
pub(super) use oteryn_gameplay_dispatch_quests::gameplay_transport::quest_callbacks::phosphorus::{allows_step, note_arrival, tick_owned};
