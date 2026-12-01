//! Placement and refusal mapping for the fixed Soul War reward chest.
use crate::durability::reward_claim_mint::{RewardClaimMintError, RewardClaimRefusal};
use crate::{UseDisposition, map::overlay::TilePos};

pub fn is_source_chest(position: TilePos) -> bool {
    // Crystal201189f action-reward_soul_war.lua:4-28 registers this position.
    // BundleMap TilePos is native negative depth; carrier z is converted once for reach.
    position
        == (TilePos {
            x: 33620,
            y: 31400,
            floor: -10,
        })
}

pub fn disposition(error: &RewardClaimMintError) -> UseDisposition {
    match error {
        RewardClaimMintError::Refused(
            RewardClaimRefusal::MainBackpackFull
            | RewardClaimRefusal::CarryingCapacity
            | RewardClaimRefusal::NoMainBackpack,
        ) => UseDisposition::NoRoom,
        _ => UseDisposition::Rejected,
    }
}

#[cfg(test)]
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
