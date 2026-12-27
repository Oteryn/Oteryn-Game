//! The database half of `oteryn-gameplay-dispatch-monsters`' source attacks: the party levels of one
//! turn and the detached map read of the beam of Ghulosh.
mod ghulosh_beam;
use super::*;

pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_core::gameplay_transport::monster_profile_cycle::physical_spell::ReferenceParties;
pub(super) use oteryn_gameplay_dispatch_monsters::gameplay_transport::monster_profile_cycle::physical_spell::{is_detached_ghulosh_beam, reaches_players};
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_monsters::gameplay_transport::monster_profile_cycle::physical_spell::{drain_due_through, next_source_due_time};
#[cfg(test)]
pub(crate) use oteryn_gameplay_dispatch_monsters::gameplay_transport::monster_profile_cycle::physical_spell::read_reference_parties;
