//! Mechanic-specific composition for `ComposedFreshAdmission`.

use super::*;

pub(super) use oteryn_gameplay_dispatch_composedadm::{familiar_login, house_hireling_view};

struct DispatchAdmissionDiagnostics;

impl oteryn_gameplay_dispatch_core::composedadm_seam::AdmissionDiagnostics
    for DispatchAdmissionDiagnostics
{
    fn connection_trace() -> Option<String> {
        connection::diagnostic_connection_trace().map(format_connection_trace)
    }
}

#[cfg(test)]
tokio::task_local! {
    pub(super) static FRESH_ENTRY_BARRIER: std::sync::Arc<FreshEntryBarrier>;
    pub(super) static FRESH_COMMIT_ACK_BARRIER:
        std::sync::Arc<(tokio::sync::Notify, tokio::sync::Notify)>;
    pub(super) static FRESH_SPELL_ADMISSION_BARRIER:
        std::sync::Arc<(tokio::sync::Notify, tokio::sync::Notify)>;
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

mod achievements;
mod admission;
mod combat;
mod control_loss;
mod death;
mod familiar;
mod first_entry;
mod grace_expiry;
#[path = "house_hireling_view.rs"]
mod hireling_projection;
mod items;
mod npc;
mod objects;
mod premium;
mod progression;
mod quest;
mod release;
mod resume;
mod spells;
mod training;
mod vitals;
mod wheel;
mod wheel_gift;
mod world_map;
