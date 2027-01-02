//! Core part of `gameplay_transport::kill_reward::orc_sam_backpack`, moved unchanged from `oteryn-gameplay-dispatch`.

use crate::combat::LootSelectionAlgorithm;
use crate::combat::LootTableDefinition;
use crate::combat::LootTableEntry;
use crate::content::REFERENCE_LOOT_PROBABILITY_PPM_SCALE;

pub fn ordinary_entries<'a>(
    creature: &str,
    entries: &'a [LootTableEntry],
) -> impl Iterator<Item = &'a LootTableEntry> {
    let raid_orc = creature == RAID.orc;
    entries
        .iter()
        .filter(move |entry| !raid_orc || entry.item.production_key != RAID.backpack)
}

/// Temporarily extract the backpack so scheduled rates affect only the ordinary table.
/// Reappending it keeps it outside the prefix used by daily and scheduled extra rolls.
pub(super) fn take(creature: &str, table: &mut LootTableDefinition) -> Option<LootTableEntry> {
    if creature != RAID.orc {
        return None;
    }
    let index = table
        .entries
        .iter()
        .position(|entry| entry.item.production_key == RAID.backpack)?;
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
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RaidContent {
    pub orc: &'static str,
    pub backpack: &'static str,
}

// Invalid embedded content is a build defect.
#[allow(clippy::expect_used)]
pub static RAID: std::sync::LazyLock<RaidContent> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../../content/loot/orc-backpack.json"
    ))
    .expect("invalid loot/orc-backpack content")
});

#[test]
fn load_raid_content() {
    assert!(!RAID.orc.is_empty());
}
