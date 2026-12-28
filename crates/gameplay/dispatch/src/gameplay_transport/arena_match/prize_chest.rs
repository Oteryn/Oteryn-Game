//! The fifteen prize chests of the Svargrond arena. A USE of one makes the same claim as the
//! arena window. Crystal 201189f8 data-global/startup/tables/chest.lua:2308-2420.
use super::ComposedFreshAdmission;
use crate::foundation::ExactActorRef;
use crate::gameplay_transport::connection::{UseCommand, UseOutcome};
#[cfg(test)]
use oteryn_gameplay_dispatch_quests::gameplay_transport::arena_match::prize_chest::prizes;
#[cfg(test)]
use oteryn_protocol_oteryn::arena::ArenaAction as A;
#[cfg(test)]
use oteryn_protocol_oteryn::world_object::UseDisposition;
use oteryn_protocol_oteryn::world_object::WorldObjectTarget;

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(in crate::gameplay_transport) async fn use_arena_prize_chest(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        map: &crate::map::boot::BundleMap,
        target: &WorldObjectTarget,
    ) -> Option<UseOutcome> {
        self.quests()
            .use_arena_prize_chest(actor, command, map, target)
            .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::durability::arena_match::donor;
    use oteryn_gameplay_dispatch_quests::gameplay_transport::arena_match::prize_chest::answer;
    use oteryn_protocol_oteryn::arena::ArenaDisposition as D;

    #[test]
    fn every_arena_chest_names_a_donor_prize() {
        let chests = prizes().collect::<Vec<_>>();
        assert_eq!(chests.len(), 15);
        for (unique, claim) in &chests {
            let A::ClaimReward {
                rank,
                category,
                choice,
            } = *claim
            else {
                unreachable!()
            };
            assert!(donor::reward(rank, category, choice).is_some(), "{unique}");
        }
        let claim = |rank, category, choice| A::ClaimReward {
            rank,
            category,
            choice,
        };
        // chest.lua:2316 the greenhorn backpack, :2384 and :2414 the first and the last chest of
        // the warlord.
        for (unique, expected) in [
            (6221, claim(1, 2, 1)),
            (6230, claim(3, 1, 1)),
            (6234, claim(3, 3, 3)),
        ] {
            assert!(chests.contains(&(unique, expected)), "{unique}");
        }
    }

    #[test]
    fn an_emptied_or_unearned_chest_is_empty() {
        assert_eq!(answer(D::Applied), UseDisposition::Committed);
        assert_eq!(answer(D::AlreadyClaimed), UseDisposition::NothingToUse);
        assert_eq!(answer(D::WrongState), UseDisposition::NothingToUse);
        assert_eq!(answer(D::InventoryFull), UseDisposition::NoRoom);
        assert_eq!(answer(D::Busy), UseDisposition::Rejected);
    }
}
