//! Crystal 201189f:data-global/scripts/quests/the_order_of_the_stag/isle_of_ada_world.lua:20–165.
//! Crystal marks the raid odds, blocks, population and refill period as estimates.
use super::Position;

crate::quest::const_facts::facts!(include_str!("../../../../../../content/quests/stag-surface.json"),
    source: Key,
    boss: Key,
    boss_at: Position,
    harpy: Key,
    blocks: [Position;15],
);
const _: &str = DATA.source;
pub const BOSS: &str = DATA.boss;
pub const BOSS_AT: Position = DATA.boss_at;
pub const HARPY: &str = DATA.harpy;

mod settings {
    use crate::quest::native_facts::facts;
    facts! {
        "../../../../../../content/quests/native-facts/stag-raid.json",
        pub RAID_CHANCE_PERCENT: u8,
        pub REFILL_MS: u64,
        pub HARPIES_PER_BLOCK: usize,
    }
}
pub use settings::{HARPIES_PER_BLOCK, RAID_CHANCE_PERCENT, REFILL_MS};

#[test]
fn loads_stag_raid() -> Result<(), serde_json::Error> {
    let parsed: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../../content/quests/native-facts/stag-raid.json"
    ))?;
    assert_eq!(
        parsed,
        serde_json::json!({"RAID_CHANCE_PERCENT":RAID_CHANCE_PERCENT,"REFILL_MS":REFILL_MS,"HARPIES_PER_BLOCK":HARPIES_PER_BLOCK})
    );
    Ok(())
}

pub const BLOCKS: [Position; 15] = DATA.blocks;

#[cfg(test)]
#[test]
fn stag_catalogue_invariants() {
    assert_eq!(
        DATA.blocks
            .iter()
            .collect::<std::collections::BTreeSet<_>>()
            .len(),
        15
    );
}
