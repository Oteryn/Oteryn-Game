//! TibiaWiki's Raid article identifies the backpack as loot selected at raid spawn.
use crate::combat::LootTableEntry;

use oteryn_gameplay_dispatch_core::gameplay_transport::kill_reward::orc_sam_backpack::{
    BACKPACK, ORC,
};

pub(super) fn ordinary_entries<'a>(
    creature: &str,
    entries: &'a [LootTableEntry],
) -> impl Iterator<Item = &'a LootTableEntry> {
    let raid_orc = creature == ORC;
    entries
        .iter()
        .filter(move |entry| !raid_orc || entry.item.production_key != BACKPACK)
}
