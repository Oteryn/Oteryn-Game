//! The fifteen prize chests of the Svargrond arena. A USE of one makes the same claim as the
//! arena window. Crystal 201189f8 data-global/startup/tables/chest.lua:2308-2420.
use super::*;
use crate::gameplay_transport::bundle_chest::outcome;
use crate::gameplay_transport::connection::{UseCommand, UseOutcome};
use crate::gameplay_transport::session_ingress::UseReceipt;
use crate::gameplay_transport::world_map::{MapViewSource, resolve_map_target};
use oteryn_protocol_oteryn::world_object::{UseDisposition, WorldObjectTarget};

const FIRST_CHEST: u16 = 6220;

/// Every difficulty has a present, a backpack and three weapons, in this order.
const PRIZES: [(u8, u8); 5] = [(1, 1), (2, 1), (3, 1), (3, 2), (3, 3)];

/// The unique id of every prize chest and the claim it makes.
fn prizes() -> impl Iterator<Item = (u16, A)> {
    (1..=3_u8)
        .flat_map(|rank| {
            PRIZES.map(|(category, choice)| A::ClaimReward {
                rank,
                category,
                choice,
            })
        })
        .zip(FIRST_CHEST..)
        .map(|(claim, unique)| (unique, claim))
}

const fn answer(disposition: D) -> UseDisposition {
    match disposition {
        D::Applied => UseDisposition::Committed,
        // One prize per difficulty, and none before the difficulty is won: "It is empty."
        D::AlreadyClaimed | D::WrongState => UseDisposition::NothingToUse,
        D::InventoryFull => UseDisposition::NoRoom,
        _ => UseDisposition::Rejected,
    }
}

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
        let (Some(supplied), Ok(id), Ok(payload)) = (
            command.item_fence,
            CommandId::new(command.command_id),
            wire::encode_match_request(claim),
        ) else {
            return UseDisposition::Rejected;
        };
        let (world, channel) = {
            let runtime = self.runtime.lock().await;
            let Ok(position) = runtime.read_actor_position(actor) else {
                return UseDisposition::Rejected;
            };
            let at = position.position();
            if at.x.abs_diff(i32::from(chest.x)) > 1
                || at.y.abs_diff(i32::from(chest.y)) > 1
                || i32::from(at.floor) != -i32::from(chest.floor)
            {
                return UseDisposition::TooFar;
            }
            let binding = runtime.binding();
            let Some(channel) = binding.channel_id() else {
                return UseDisposition::Rejected;
            };
            (binding.world_id(), channel)
        };
        if !self
            .states
            .world_gate
            .lock()
            .is_ok_and(|mut gate| gate.admit(actor, self.clock_origin.elapsed()))
        {
            return UseDisposition::Exhausted;
        }
        self.mark_use_receipt(command, Some(UseReceipt::RewardMint));
        let caller = ArenaCaller {
            actor,
            supplied,
            world,
            channel,
        };
        let cause = CommandRef::new(command.game_session_id, id);
        // Without an answer the claim may have been saved: its receipt settles this USE.
        let Some(result) = self
            .arena_match_native(caller, cause.into(), claim, &payload, None, None)
            .await
            .and_then(|bytes| wire::decode_match_result(&bytes).ok())
        else {
            return UseDisposition::Rejected;
        };
        self.publish_arena_journal(command.game_session_id, claim, &result);
        let disposition = answer(result.disposition);
        self.complete_consumable(command, disposition);
        disposition
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
