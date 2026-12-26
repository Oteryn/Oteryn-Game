//! Extra donor callbacks use the ordinary corpse loot plan and its existing mint receipts.

use crate::combat::{LootDefinitionRef, LootTableDefinition, LootTableEntry};

/// Append only after stamina and ordinary loot modifiers. The callbacks already made their
/// source draws; each selected item is one unit, independent of Gut/Prey/event multipliers.
pub fn append_callback_loot(table: &mut LootTableDefinition, items: &[LootDefinitionRef]) {
    table
        .entries
        .extend(items.iter().map(|item| LootTableEntry {
            item: item.clone(),
            min_count: 1,
            max_count: 1,
            probability_ppm: Some(1_000_000),
            details: Default::default(),
        }));
}
