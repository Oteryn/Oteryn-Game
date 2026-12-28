//! The database half of the Soul War source callbacks: the taints of the current players, the entry
//! clock and the timers and deaths that read through a transaction. The callbacks themselves are in
//! `oteryn-gameplay-dispatch-monsters`.
use crate::foundation::ExactActorRef;

mod entry;
mod entry_state;
pub(super) mod player_source;
mod taint_five;
pub(super) mod taints;
#[cfg(test)]
pub(super) use player_source::publish_command_source;
#[cfg(test)]
pub(super) use taints::source_player_census;
pub(super) use taints::taint_readers;

#[cfg(test)]
#[allow(unused_imports)]
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::soul_war_callbacks::source_actor;
#[cfg(test)]
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::soul_war_callbacks::{
    SoulWarCallbacks, torment,
};
#[cfg(test)]
pub(super) use oteryn_gameplay_dispatch_monsters::gameplay_transport::soul_war_callbacks::drive_attack_due_through;
pub(super) use oteryn_gameplay_dispatch_monsters::gameplay_transport::soul_war_callbacks::{
    greed, initial_helper_key,
};
