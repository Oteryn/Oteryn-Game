//! WU26-06 Temple Teleport Scroll (`docs/contracts/TEMPLE_TELEPORT_SCROLL_V1.md`): the Channel
//! owner's use of item 25718 from the carried tree. PREPARE refuses a NOLOGOUT cell, a logout
//! block and a protection-zone block, resolves the home temple and checks its landing; the
//! native item-use writer burns the scroll with its use row and, before COMMIT, moves the actor
//! to the free landing closest to the temple. No landing rolls the burn back, so the scroll is
//! never consumed without the move. An expired scroll is removed by the Item deadline owner,
//! not by a use; a use that races its deadline is refused with nothing written. English
//! TibiaWiki "Temple Teleport Scroll"; Winter Update 2026 thread 565.
#[cfg(test)]
use crate::foundation::MovementLocalPosition;
#[cfg(test)]
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_items::gameplay_transport::item_use::temple_scroll::temple_landing;
#[cfg(test)]
use oteryn_gameplay_dispatch_items::gameplay_transport::item_use::temple_scroll::{
    TempleScrollRefusal, landing_candidates, temple_scroll_refusal,
};
#[cfg(test)]
use oteryn_protocol_oteryn::world_object::UseDisposition;

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod tests {
    use super::*;

    #[test]
    fn temple_scroll_refusals_follow_the_contract_order() {
        assert_eq!(temple_scroll_refusal(Some(false), false, false), None);
        assert_eq!(
            temple_scroll_refusal(Some(true), true, true),
            Some(TempleScrollRefusal::NoLogoutZone)
        );
        assert_eq!(
            temple_scroll_refusal(None, false, false),
            Some(TempleScrollRefusal::NoLogoutZone)
        );
        assert_eq!(
            temple_scroll_refusal(Some(false), true, true),
            Some(TempleScrollRefusal::InFight)
        );
        assert_eq!(
            temple_scroll_refusal(Some(false), false, true),
            Some(TempleScrollRefusal::PzBlocked)
        );
    }

    #[test]
    fn temple_landings_start_at_the_temple_then_its_ring() {
        let temple = MovementLocalPosition {
            x: 10,
            y: 20,
            floor: 7,
        };
        let candidates = landing_candidates(temple);
        assert_eq!(candidates[0], temple);
        assert_eq!(
            candidates[1],
            MovementLocalPosition {
                x: 9,
                y: 19,
                floor: 7
            }
        );
        assert_eq!(
            candidates[8],
            MovementLocalPosition {
                x: 11,
                y: 21,
                floor: 7
            }
        );
        let mut seen = candidates.to_vec();
        seen.sort_by_key(|p| (p.x, p.y));
        seen.dedup();
        assert_eq!(seen.len(), 9);
        assert!(
            candidates.iter().all(|p| p.floor == 7
                && (p.x - temple.x).abs() <= 1
                && (p.y - temple.y).abs() <= 1)
        );
    }

    #[test]
    fn temple_scroll_refusals_use_the_existing_dispositions() {
        assert_eq!(
            TempleScrollRefusal::NoLogoutZone.disposition(),
            UseDisposition::NotPossible
        );
        assert_eq!(
            TempleScrollRefusal::InFight.disposition(),
            UseDisposition::NotPossible
        );
        assert_eq!(
            TempleScrollRefusal::PzBlocked.disposition(),
            UseDisposition::PzBlocked
        );
    }
}
