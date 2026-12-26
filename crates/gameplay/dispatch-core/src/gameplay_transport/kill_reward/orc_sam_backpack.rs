//! Core part of `gameplay_transport::kill_reward::orc_sam_backpack`, moved unchanged from `oteryn-gameplay-dispatch`.

use crate::combat::LootSelectionAlgorithm;
use crate::combat::LootTableDefinition;
use crate::combat::LootTableEntry;
use crate::content::REFERENCE_LOOT_PROBABILITY_PPM_SCALE;

pub const ORC: &str = "oteryn:creature.orc_sambackpack";

pub const BACKPACK: &str = "oteryn:item.tibia.i3244";

/// Temporarily extract the backpack so scheduled rates affect only the ordinary table.
/// Reappending it keeps it outside the prefix used by daily and scheduled extra rolls.
pub(super) fn take(creature: &str, table: &mut LootTableDefinition) -> Option<LootTableEntry> {
    if creature != ORC {
        return None;
    }
    let index = table
        .entries
        .iter()
        .position(|entry| entry.item.production_key == BACKPACK)?;
    if let LootSelectionAlgorithm::DailyBoosted {
        boosted_entries, ..
    } = &mut table.algorithm
        && index < *boosted_entries
    {
        *boosted_entries -= 1;
    }
    let mut entry = table.entries.remove(index);
    if entry.probability_ppm == Some(REFERENCE_LOOT_PROBABILITY_PPM_SCALE) {
        // Use the planner's rated ceiling to preserve the authored guarantee under loot variance.
        entry.details.rated_probability_ppm = Some(2 * REFERENCE_LOOT_PROBABILITY_PPM_SCALE);
    }
    Some(entry)
}
