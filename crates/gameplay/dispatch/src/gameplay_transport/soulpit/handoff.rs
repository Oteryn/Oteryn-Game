//! Adapter boundary to the shared boss activity owner, never an alternative scope owner.
//! PR #2768 answers 6542715454 and 6542791914 assign enter/return/recovery to #2769.

use super::super::connection::UseCommand;
use crate::durability::item_mint::TypedDefinitionRef;
use crate::foundation::ExactActorRef;

/// Source custody selected from the pinned inventory after a historical receipt probe.
/// The shared owner revalidates it in `write_soulpit_entry_in_transaction` before commit.
#[derive(Debug, Clone)]
pub struct SoulpitCoreSelection {
    pub item_instance_id: [u8; 16],
    pub definition: TypedDefinitionRef,
}

#[derive(Debug, Clone)]
pub enum SoulpitSelection {
    Core(SoulpitCoreSelection),
    Soulseals { species: String },
}
#[derive(Debug, Clone)]
pub struct SoulpitEntryIntent {
    pub actor: ExactActorRef,
    pub command: UseCommand,
    pub encoded_intent: Vec<u8>,
    /// `None` probes only: return the exact recorded result or `None`, without a write.
    pub selected: Option<SoulpitSelection>,
}

/// The one concrete shared activity owner, backed by the existing native handoff.
pub use super::handoff_owner::NativeSoulpitHandoff as BossActivityHandoff;

pub use oteryn_gameplay_dispatch_core::gameplay_transport::soulpit::handoff::BossActivityHandoffSlot;
