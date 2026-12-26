//! Mechanic-specific composition for `ComposedFreshAdmission`.

use super::node_metrics::{RuntimeGuard, RuntimeUser, wait_runtime};
use super::*;

#[cfg(test)]
tokio::task_local! {
    pub(super) static FRESH_ENTRY_BARRIER: std::sync::Arc<FreshEntryBarrier>;
    pub(super) static FRESH_COMMIT_START_BARRIER: std::sync::Arc<FreshCommitStartBarrier>;
    pub(super) static FRESH_COMMIT_ACK_BARRIER:
        std::sync::Arc<(tokio::sync::Notify, tokio::sync::Notify)>;
    pub(super) static FRESH_SPELL_ADMISSION_BARRIER:
        std::sync::Arc<(tokio::sync::Notify, tokio::sync::Notify)>;
}

#[cfg(test)]
#[derive(Default)]
pub(super) struct FreshCommitStartBarrier {
    pub(super) ready: tokio::sync::Notify,
    pub(super) proceed: tokio::sync::Notify,
    pub(super) unavailable_once: std::sync::atomic::AtomicBool,
    pub(super) after_premium_refusal: Option<std::sync::Arc<dyn Fn() + Send + Sync>>,
    pub(super) prepared: std::sync::Mutex<
        Option<(
            crate::durability::fresh_admission_composition::FreshAdmissionComposition,
            FreshAdmissionCommitRequestV1,
        )>,
    >,
}

#[cfg(test)]
#[derive(Default)]
pub(super) struct FreshEntryBarrier {
    pub(super) resolving: tokio::sync::Notify,
    pub(super) writer_locked: tokio::sync::Notify,
    pub(super) finished_resolving: tokio::sync::Notify,
    pub(super) writer_released: tokio::sync::Notify,
}

#[cfg(test)]
#[derive(Default)]
pub(super) struct FamiliarLoginCheckoutProbe {
    pub(super) seed_barrier: std::sync::Arc<(tokio::sync::Notify, tokio::sync::Notify)>,
    pub(super) seed_started: std::cell::Cell<bool>,
    pub(super) backpack: std::cell::Cell<u32>,
    pub(super) kit: std::cell::Cell<u32>,
    pub(super) placement: std::cell::Cell<u32>,
    pub(super) hold_first_write: bool,
    pub(super) writes: std::cell::Cell<u32>,
    pub(super) checkout_misses: std::cell::Cell<u32>,
}

#[cfg(test)]
tokio::task_local! {
    pub(super) static FAMILIAR_LOGIN_CHECKOUT: FamiliarLoginCheckoutProbe;
}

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
mod items;
mod npc;
mod objects;
#[cfg(test)]
pub(super) use objects::{DOOR_OPERAND_BARRIER, KEY_INVENTORY_CHECKOUT};
mod premium;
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
mod wheel_gift;
mod world_map;

pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::composed_admission::current_item_actor;
