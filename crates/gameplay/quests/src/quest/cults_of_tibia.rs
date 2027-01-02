//! Closed Barkless symbol rule, evaluated from one locked quest snapshot.
//!
//! Source: zimbadev/crystalserver@201189f871d23597b82caf88fd611454a2ddefb8:
//! data-global/scripts/quests/cults_of_tibia/actions_cult_symbol.lua:1-52,
//! data/libs/functions/bit.lua:10-41 (membership test and bitwise OR).
//! The canonical tracks are already owned by this quest in quest-state.json.

use super::QuestRefusal;

// Positions follow source symbol order, with native negative floors.
// The Use selector also requires action binding 5535.
use crate::quest::mechanic_facts::facts;

facts!(
    "../../../../../content/quests/mechanic-facts/cults-of-tibia.json",
    pub QUEST: str = quest,
    pub MISSION: str = mission,
    pub TEMP: str = temp,
    pub OBJECTS: str = objects,
    pub SYMBOL_COUNT: u8 = symbol_count,
    pub SYMBOL_POSITIONS: [position; 13] = symbol_positions,
    REQUIRED_OBJECTS: i64 = required_objects,
    COMPLETE_MISSION: i64 = complete_mission,
);

const _: () = {
    assert!(SYMBOL_COUNT as usize == SYMBOL_POSITIONS.len());
    let mut i = 0;
    while i < SYMBOL_POSITIONS.len() {
        let (x, y, z) = SYMBOL_POSITIONS[i];
        let mut j = 0;
        while j < i {
            let (a, b, c) = SYMBOL_POSITIONS[j];
            assert!(x != a || y != b || z != c, "duplicate symbol");
            j += 1;
        }
        i += 1;
    }
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Snapshot {
    pub mission: i64,
    pub temp: i64,
    pub objects: i64,
}

/// Apply one of the thirteen map symbols without a mission-start prerequisite.
///
/// `StageMismatch` means the donor makes no mutation: a repeated symbol or a
/// completed collection whose mission already reached four. A collection with
/// ten objects but a lower mission still repairs that mission, without counting
/// another symbol. The durable caller must evaluate and commit all three tracks
/// together; this function does not read an advisory session copy.
pub fn apply_symbol(symbol: u8, snapshot: Snapshot) -> Result<Snapshot, QuestRefusal> {
    if symbol >= SYMBOL_COUNT {
        return Err(QuestRefusal::NotSupported);
    }
    let objects = snapshot.objects.max(0);
    if objects >= REQUIRED_OBJECTS {
        if snapshot.mission >= COMPLETE_MISSION {
            return Err(QuestRefusal::StageMismatch);
        }
        return Ok(Snapshot {
            mission: COMPLETE_MISSION,
            ..snapshot
        });
    }

    let temp = snapshot.temp.max(0);
    let bit = 1_i64 << symbol;
    if temp & bit != 0 {
        return Err(QuestRefusal::StageMismatch);
    }
    let objects = objects + 1;
    Ok(Snapshot {
        mission: if objects == REQUIRED_OBJECTS {
            COMPLETE_MISSION
        } else {
            snapshot.mission
        },
        temp: temp | bit,
        objects,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn start() -> Snapshot {
        Snapshot {
            mission: 3,
            temp: 0,
            objects: 0,
        }
    }

    #[test]
    fn repeated_symbol_does_not_count_twice() -> Result<(), QuestRefusal> {
        let first = apply_symbol(12, start())?;
        assert_eq!(first.temp, 4096);
        assert_eq!(first.objects, 1);
        assert_eq!(apply_symbol(12, first), Err(QuestRefusal::StageMismatch));
        assert_eq!(apply_symbol(12, first), Err(QuestRefusal::StageMismatch));
        Ok(())
    }

    #[test]
    fn any_ten_distinct_symbols_complete_the_collection() -> Result<(), QuestRefusal> {
        let symbols = [12, 2, 9, 7, 1, 11, 0, 10, 4, 6];
        let mut snapshot = start();
        for (index, symbol) in symbols.into_iter().enumerate() {
            snapshot = apply_symbol(symbol, snapshot)?;
            assert_eq!(snapshot.objects, (index + 1) as i64);
            assert_eq!(snapshot.mission, if index == 9 { 4 } else { 3 });
        }
        assert_eq!(snapshot.temp.count_ones(), 10);
        assert_eq!(apply_symbol(3, snapshot), Err(QuestRefusal::StageMismatch));
        Ok(())
    }

    #[test]
    fn final_count_repairs_a_lower_mission_without_touching_count_or_bits() {
        let snapshot = Snapshot {
            mission: 2,
            temp: 1023,
            objects: 10,
        };
        assert_eq!(
            apply_symbol(12, snapshot),
            Ok(Snapshot {
                mission: 4,
                ..snapshot
            })
        );
    }

    #[test]
    fn complete_collection_keeps_later_mission_unchanged() {
        let snapshot = Snapshot {
            mission: 7,
            temp: 1023,
            objects: 10,
        };
        assert_eq!(apply_symbol(12, snapshot), Err(QuestRefusal::StageMismatch));
    }

    #[test]
    fn tenth_symbol_retains_donor_unconditional_mission_write() {
        let snapshot = Snapshot {
            mission: 7,
            temp: 511,
            objects: 9,
        };
        assert_eq!(
            apply_symbol(12, snapshot),
            Ok(Snapshot {
                mission: 4,
                temp: 4607,
                objects: 10,
            })
        );
    }

    #[test]
    fn no_mission_gate_and_negative_legacy_counters_normalize_as_donor() {
        assert_eq!(
            apply_symbol(
                0,
                Snapshot {
                    mission: -1,
                    temp: -1,
                    objects: -1,
                },
            ),
            Ok(Snapshot {
                mission: -1,
                temp: 1,
                objects: 1,
            })
        );
    }

    #[test]
    fn a_symbol_outside_the_pinned_table_is_refused() {
        assert_eq!(
            apply_symbol(SYMBOL_COUNT, start()),
            Err(QuestRefusal::NotSupported)
        );
    }
}
