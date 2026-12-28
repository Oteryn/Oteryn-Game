//! Adapter boundary to the shared boss activity owner, never an alternative scope owner.
//! PR #2768 answers 6542715454 and 6542791914 assign enter/return/recovery to #2769.

/// The one concrete shared activity owner, backed by the existing native handoff.
pub use super::handoff_owner::NativeSoulpitHandoff as BossActivityHandoff;

pub use oteryn_gameplay_dispatch_activities::gameplay_transport::soulpit::handoff::{
    SoulpitCoreSelection, SoulpitEntryIntent, SoulpitSelection,
};
pub use oteryn_gameplay_dispatch_core::gameplay_transport::soulpit::handoff::BossActivityHandoffSlot;
