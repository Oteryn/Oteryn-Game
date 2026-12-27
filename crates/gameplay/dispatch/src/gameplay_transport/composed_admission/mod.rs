//! Mechanic-specific composition for `ComposedFreshAdmission`.

use super::node_metrics::{RuntimeUser, wait_runtime};
use super::*;
#[cfg(test)]
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::composed_admission::{
    FAMILIAR_LOGIN_CHECKOUT, FamiliarLoginCheckoutProbe,
};

/// Monster casts that take the spell lane while first entry proves its loaded state.
#[cfg(test)]
#[derive(Default)]
pub(super) struct FirstEntryLaneProbe {
    pub(super) casts: usize,
    /// Complete state loads started so far.
    pub(super) loads: std::cell::Cell<u32>,
    /// `loads` at each cast.
    pub(super) interventions: std::cell::RefCell<Vec<u32>>,
}

#[cfg(test)]
tokio::task_local! {
    pub(super) static FIRST_ENTRY_LANE: FirstEntryLaneProbe;
}

mod achievements;
mod admission;
mod combat;
mod control_loss;
mod death;
pub(super) mod death_handover;
mod familiar;
mod first_entry;
mod grace_expiry;
use oteryn_gameplay_dispatch_core::gameplay_transport::composed_admission::items;
#[cfg(test)]
#[allow(unused_imports)]
use oteryn_gameplay_dispatch_core::gameplay_transport::composed_admission::npc;
mod objects;
#[cfg(test)]
pub(super) use objects::{DOOR_OPERAND_BARRIER, KEY_INVENTORY_CHECKOUT};
use oteryn_gameplay_dispatch_core::gameplay_transport::composed_admission::premium;
mod progression;
mod quest;
mod release;
#[cfg(test)]
pub(super) use release::{CONDITION_RELEASE_PROBE, HolderCheckoutProbe, MONK_RELEASE_PROBE};
mod release_deferred;
mod resume;
mod spells;
mod training;
mod vitals;
mod wheel;
mod world_map;

pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::composed_admission::current_item_actor;

#[cfg(test)]
#[allow(unused_imports)]
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::composed_admission::{
    FRESH_COMMIT_ACK_BARRIER, FRESH_COMMIT_START_BARRIER, FRESH_ENTRY_BARRIER,
    FRESH_SPELL_ADMISSION_BARRIER, FreshCommitStartBarrier, FreshEntryBarrier,
};
