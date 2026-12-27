//! The fifteen prize chests of the Svargrond arena. A USE of one makes the same claim as the
//! arena window. Crystal 201189f8 data-global/startup/tables/chest.lua:2308-2420.
use super::ComposedFreshAdmission;
use crate::foundation::ExactActorRef;
use crate::gameplay_transport::bundle_chest::outcome;
use crate::gameplay_transport::connection::{UseCommand, UseOutcome};
use crate::gameplay_transport::world_map::{MapViewSource, resolve_map_target};
use oteryn_gameplay_dispatch_quests::gameplay_transport::arena_match::prize_chest::prizes;
use oteryn_protocol_oteryn::arena::ArenaAction as A;
use oteryn_protocol_oteryn::world_object::{UseDisposition, WorldObjectTarget};
use std::time::Duration;

impl ComposedFreshAdmission<'_, '_, '_> {
    /// `None` leaves every other object to its own owner.
    pub(in crate::gameplay_transport) async fn use_arena_prize_chest(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        map: &crate::map::boot::BundleMap,
        target: &WorldObjectTarget,
    ) -> Option<UseOutcome> {
        let source = MapViewSource {
            overlay: &map.overlay,
            facts: &map.facts,
            content_generation: self.active_generation?.identity().client_artifact_digest(),
            reset_epoch: self.reset_epoch,
        };
        let resolved = resolve_map_target(&source, target, |key| {
            prizes().find_map(|(unique, claim)| {
                map.facts
                    .quest_callback_matches(key, Some(unique), None, None)
                    .then_some(claim)
            })
        })
        .ok()?;
        let claim = resolved.canonical?;
        let claimed = tokio::time::timeout(
            Duration::from_secs(10),
            self.claim_arena_prize(actor, command, resolved.pos, claim),
        );
        Some(outcome(claimed.await.unwrap_or(UseDisposition::Rejected)))
    }

    async fn claim_arena_prize(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        chest: crate::map::overlay::TilePos,
        claim: A,
    ) -> UseDisposition {
        self.quests()
            .claim_arena_prize(actor, command, chest, claim)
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
