//! The database half of the Soul War source callbacks: the taints of the current players, the entry
//! clock and the timers and deaths that read through a transaction. The callbacks themselves are in
//! `oteryn-gameplay-dispatch-monsters`.
use super::actor_spell::ChannelSpellStates;
use crate::content::{QualifiedNativeEntryRoom, native_gameplay::NativeGameplayState};
use crate::foundation::{ChannelRuntimeV1, ExactActorRef, MovementLocalPosition};
use crate::movement::monster_map::CurrentMonsterMap;

mod entry;
mod entry_state;
pub(super) mod megalomania;
pub(super) mod player_source;
mod taint_five;
pub(super) mod taints;
pub(super) use player_source::{plan_command_source, publish_command_source};
#[cfg(test)]
pub(super) use taints::source_player_census;
pub(super) use taints::third_policy as source_third_taint_policy;
pub(super) use taints::{refresh as refresh_taints, taint_readers};

#[cfg(test)]
#[allow(unused_imports)]
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::soul_war_callbacks::source_actor;
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::soul_war_callbacks::{
    SoulWarCallbacks, qualifies_source, torment,
};
pub(super) use oteryn_gameplay_dispatch_monsters::gameplay_transport::soul_war_callbacks::{
    drive, drive_attack_due_through, drive_retained_attack_proposal, drive_taint_one_due_through,
    greed, initial_helper_key,
};
