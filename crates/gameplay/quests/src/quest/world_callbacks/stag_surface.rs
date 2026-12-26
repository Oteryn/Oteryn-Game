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
pub const RAID_CHANCE_PERCENT: u8 = 50;
pub const REFILL_MS: u64 = 60_000;
pub const HARPIES_PER_BLOCK: usize = 3;

pub const BLOCKS: [Position; 15] = DATA.blocks;

#[cfg(test)]
#[test]
fn stag_catalogue_invariants() {
    assert_eq!(
        DATA.blocks
            .iter()
            .map(|r| r)
            .collect::<std::collections::BTreeSet<_>>()
            .len(),
        15
    );
}
