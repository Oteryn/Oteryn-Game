//! The corpse of an ordinary kill, open to its killer before it is saved (channel memory save
//! design 8.3).
//!
//! The settle of the kill plans the loot as it always did, gives the corpse and every item its
//! final id, puts them into the list and binds the corpse at once. Their MINT is saved in the
//! background. Whatever this route is not sure about keeps the route of today, where the settle
//! commits the MINT itself.
//!
//! A corpse that decays by its time alone does not even enter the list. It lies in memory, and its
//! MINT is recorded when somebody first touches it: takes from it, throws into it, moves or skins
//! it, or opens a bag in it. That MINT saves the whole corpse, atomically before what is taken.
//! One that nobody touches ends in memory and was never written. Rare loot is saved at once.

use crate::combat::{LootTableDefinition, RecordedCorpseLoot};
use crate::durability::item_mint::queued::{KillCorpseFacts, UnsavedRoots};
use oteryn_gameplay_dispatch_core::gameplay_transport::channel_journal::ChannelJournal;

/// Loot with at most this chance asks for the early save. One in a hundred.
pub const RARE_LOOT_PPM: u32 = 10_000;

/// Where the corpse of a kill goes.
pub enum CorpseRoute {
    /// The settle commits it, as without the list.
    Commit,
    /// Unsaved corpses take the room. They are saved first, and the kill is settled then.
    Wait,
    /// The list may take it, and this was read on the way.
    List(KillCorpseFacts),
}

pub fn unsaved_roots(journal: &ChannelJournal, cell: &[u8]) -> UnsavedRoots {
    let corpses = journal.unsaved_corpses();
    let drops = journal.unsaved_drops();
    UnsavedRoots {
        corpses: corpses.len(),
        // One that lies in memory alone takes no place of the scope, but one on its cell.
        on_cell: corpses.iter().filter(|corpse| corpse.cell == cell).count()
            + journal.held_on_cell(cell)
            + drops
                .iter()
                .filter(|drop| drop.item.ground.spatial_position == cell)
                .count(),
    }
}

pub fn has_rare_loot(table: &LootTableDefinition, recorded: &RecordedCorpseLoot) -> bool {
    recorded.committed_loot.iter().any(|(_, item, _)| {
        table.entries.iter().any(|entry| {
            entry.item.production_key == item.production_key
                && entry
                    .probability_ppm
                    .is_some_and(|chance| chance <= RARE_LOOT_PPM)
        })
    })
}
