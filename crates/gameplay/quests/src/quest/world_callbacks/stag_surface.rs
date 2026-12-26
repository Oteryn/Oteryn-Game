//! Crystal 201189f:data-global/scripts/quests/the_order_of_the_stag/isle_of_ada_world.lua:20–165.
//! Crystal marks the raid odds, blocks, population and refill period as estimates.
use super::Position;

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

pub const BOSS: &str = "oteryn:creature.overseer_osverger";
pub const BOSS_AT: Position = Position {
    x: 33878,
    y: 32121,
    floor: -2,
};
pub const HARPY: &str = "oteryn:creature.night_harpy";

pub const BLOCKS: [Position; 15] = [
    block(33896, 32120, -4),
    block(33888, 32144, -4),
    block(33904, 32120, -4),
    block(33880, 32104, -4),
    block(33880, 32160, -5),
    block(33872, 32176, -5),
    block(33888, 32184, -5),
    block(33840, 32176, -6),
    block(33816, 32184, -6),
    block(33856, 32192, -6),
    block(33896, 32200, -6),
    block(33848, 32208, -6),
    block(33824, 32216, -6),
    block(33808, 32224, -6),
    block(33888, 32224, -6),
];

const fn block(x: u16, y: u16, floor: i8) -> Position {
    Position { x, y, floor }
}
