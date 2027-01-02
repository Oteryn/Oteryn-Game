//! Crystal's fixed Soul War chest delivers the retained reward through the existing MINT owner.
#[cfg(test)]
use super::*;

#[cfg(test)]
#[allow(unused_imports)]
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::soul_war_reward::Pending;
#[cfg(test)]
use oteryn_gameplay_dispatch_quests::gameplay_transport::quest_callbacks::soul_war_reward::is_source_chest;

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod tests {
    use super::*;

    #[test]
    fn soul_war_reward_requires_exact_source_placement() {
        let chest = TilePos {
            x: 33620,
            y: 31400,
            floor: -10,
        };
        assert!(is_source_chest(chest));
        assert!(!is_source_chest(TilePos { floor: 10, ..chest }));
        assert!(!is_source_chest(TilePos { x: 33621, ..chest }));
    }
}
