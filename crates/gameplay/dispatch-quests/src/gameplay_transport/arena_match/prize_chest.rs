//! The fifteen prize chests of the Svargrond arena. A USE of one makes the same claim as the
//! arena window. Crystal 201189f8 data-global/startup/tables/chest.lua:2308-2420.

use crate::foundation::{CommandId, CommandRef, ExactActorRef};
use crate::gameplay_transport::arena_match::ArenaCaller;
use crate::gameplay_transport::host::{QuestHost, QuestOwner};
use oteryn_gameplay_dispatch_core::gameplay_transport::connection::UseCommand;
use oteryn_gameplay_dispatch_core::gameplay_transport::connection::UseOutcome;
use oteryn_gameplay_dispatch_core::gameplay_transport::session_ingress::pending_use::UseReceipt;
use oteryn_gameplay_dispatch_core::gameplay_transport::world_map::{
    MapViewSource, resolve_map_target,
};
use oteryn_protocol_oteryn::arena as wire;
use oteryn_protocol_oteryn::arena::{ArenaAction as A, ArenaDisposition as D};
use oteryn_protocol_oteryn::world_object::UseDisposition;
use oteryn_protocol_oteryn::world_object::WorldObjectTarget;
use std::time::Duration;

pub const FIRST_CHEST: u16 = 6220;

/// Every difficulty has a present, a backpack and three weapons, in this order.
pub const PRIZES: [(u8, u8); 5] = [(1, 1), (2, 1), (3, 1), (3, 2), (3, 3)];

/// The unique id of every prize chest and the claim it makes.
pub fn prizes() -> impl Iterator<Item = (u16, A)> {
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

pub const fn answer(disposition: D) -> UseDisposition {
    match disposition {
        D::Applied => UseDisposition::Committed,
        // One prize per difficulty, and none before the difficulty is won: "It is empty."
        D::AlreadyClaimed | D::WrongState => UseDisposition::NothingToUse,
        D::InventoryFull => UseDisposition::NoRoom,
        _ => UseDisposition::Rejected,
    }
}

impl<H: QuestHost> QuestOwner<'_, '_, '_, '_, H> {
    pub async fn claim_arena_prize(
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
            issued: std::sync::Arc::default(),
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
        self.host.complete_consumable(command, disposition);
        disposition
    }
}

impl<H: QuestHost> QuestOwner<'_, '_, '_, '_, H> {
    /// `None` leaves every other object to its own owner.
    pub async fn use_arena_prize_chest(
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
        Some(
            self.host
                .outcome(claimed.await.unwrap_or(UseDisposition::Rejected)),
        )
    }
}
