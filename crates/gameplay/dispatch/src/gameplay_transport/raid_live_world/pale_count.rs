#[cfg(test)]
use super::*;
#[cfg(test)]
use crate::content::LogicalCell;
#[cfg(test)]
use crate::durability::raid_runner::RaidStepIdentity;
#[cfg(test)]
use crate::map::floor::CellBlocker;
#[cfg(test)]
use oteryn_gameplay_encounter_rules::raid::PaleCountLair;

#[cfg(test)]
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_core::gameplay_transport::raid_live_world::pale_count::PaleCountAccess;
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_quests::gameplay_transport::raid_live_world::pale_count::{PaleCountBlocker};

#[cfg(test)]
mod tests {
    use super::*;
    use oteryn_gameplay_encounter_rules::raid::CataloguePosition;

    #[test]
    fn pale_count_closed_world_blocks_both_published_stairs_and_keeps_the_exit_clear()
    -> Result<(), Box<dyn std::error::Error>> {
        let generation = crate::foundation::ScopeOwnershipGeneration::new(1)?;
        let exit = LogicalCell {
            x: 33001,
            y: 32431,
            z: 12,
        };
        let ordinary = std::collections::BTreeSet::new();
        let blocker = PaleCountBlocker {
            party_walkthrough: None,
            inner: &ordinary,
            closed_lair: PaleCountBlocker::closed_lair_from(None, generation, None),
        };
        for x in [33001, 33002] {
            assert!(blocker.blocks(LogicalCell {
                x,
                y: 32432,
                ..exit
            }));
        }
        assert!(blocker.blocks(LogicalCell {
            x: 32940,
            y: 32406,
            z: 14
        }));
        assert!(!blocker.blocks(exit));
        Ok(())
    }

    #[test]
    fn a_closed_pale_count_lair_blocks_entry_but_lets_a_player_inside_walk_out()
    -> Result<(), Box<dyn std::error::Error>> {
        let at = |x, y| CataloguePosition { x, y, floor: 7 };
        let lair = PaleCountLair {
            from: at(100, 100),
            to: at(110, 110),
            exit: at(99, 99),
            entrance: Some([at(98, 100), at(98, 101)]),
        };
        let generation = crate::foundation::ScopeOwnershipGeneration::new(1)?;
        let access = Some(PaleCountAccess {
            lair,
            identity: RaidStepIdentity {
                firing_id: [9; 16],
                channel: crate::foundation::ChannelId::decode(&[
                    1, 0, 0, 0, 0, 2, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, 2,
                ])?,
                generation,
                ordinal: 1,
            },
            deadline: None,
        });
        let position = |x, y| MovementLocalPosition { x, y, floor: 7 };
        assert!(
            PaleCountBlocker::closed_lair_from(access, generation, Some(position(99, 99)))
                .is_some()
        );
        assert!(
            PaleCountBlocker::closed_lair_from(access, generation, Some(position(105, 105)))
                .is_none()
        );
        Ok(())
    }
}
