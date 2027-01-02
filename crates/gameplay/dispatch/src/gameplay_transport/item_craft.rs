//! CRAFT-1: existing bounded USE/use-with → current map station → atomic item owner.

use super::ComposedFreshAdmission;
use super::connection::{FreshAdmissionAuthority, UseCommand, UseOutcome};
use super::item_view::{ItemKey, SessionItemView};
#[cfg(test)]
use crate::durability::item_mint::TypedDefinitionRef;
use crate::foundation::ExactActorRef;
#[cfg(test)]
use crate::foundation::{CommandId, CommandRef};
#[cfg(test)]
use oteryn_protocol_oteryn::world_object::UseDisposition;
use oteryn_protocol_oteryn::world_object::{MapUseTarget, UseIntent, UseTarget};

pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::item_craft::FishingTry;

mod dispenser;
#[cfg(test)]
pub(in crate::gameplay_transport) use dispenser::{
    DISPENSER_ACK_BARRIER, DISPENSER_COLLISION_BARRIER,
};
pub(super) mod enchanting;
mod harvest;
mod planting;
pub(super) mod rope;
mod skinning;
#[cfg(test)]
use oteryn_gameplay_dispatch_items::gameplay_transport::item_craft::carried_craft_feedback;
#[cfg(test)]
pub(super) use oteryn_gameplay_dispatch_items::gameplay_transport::item_craft::{
    CRAFT_RECEIPT_BARRIER, FISHING_CHECKOUT_BARRIER, HARVEST_INITIAL_READ_BARRIER,
    HOLD_EVENT_CRAFT_HOLDER, STALL_EVENT_CRAFT_COMMIT,
};
#[cfg(test)]
pub(super) use oteryn_gameplay_dispatch_items::gameplay_transport::item_craft::{
    carried_ingredient_action_allowed, dirty_loot_roll,
};
#[cfg(test)]
pub(super) use skinning::FAIL_SKINNING_PROJECTION;
pub(super) mod terrain;
#[cfg(test)]
pub(super) use oteryn_gameplay_dispatch_combat::gameplay_transport::attack::skill_training::FISHING_CREDIT_ATTEMPTS;

pub(super) async fn dispatch<A: FreshAdmissionAuthority>(
    authority: &A,
    actor: ExactActorRef,
    command: UseCommand,
    intent: UseIntent,
    view: Option<&SessionItemView>,
) -> Option<UseOutcome> {
    let source = match intent.target {
        UseTarget::Item(handle) => view.and_then(|v| v.resolve(handle)),
        _ => None,
    };
    let target = match &intent.use_with_map_item {
        Some(MapUseTarget::Item(handle)) => view.and_then(|v| v.resolve(*handle)),
        _ => None,
    };
    authority
        .use_craft(actor, command, intent, source, target)
        .await
}

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn use_cooking_conversion(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        intent: UseIntent,
        source: Option<ItemKey>,
        target: Option<ItemKey>,
    ) -> Option<UseOutcome> {
        if matches!(
            intent.use_with_map_item.as_ref(),
            Some(MapUseTarget::Item(_))
        ) {
            match self
                .use_carried_quest_item_targeted(actor, command, &intent, source, target)
                .await
            {
                Ok(Some(outcome)) => return Some(outcome),
                Ok(None) => {}
                Err(()) => return None,
            }
        }
        match self
            .use_carried_quest_recipe(actor, command, &intent, source, target)
            .await
        {
            Ok(Some(outcome)) => return Some(outcome),
            Ok(None) => {}
            Err(()) => return None,
        }
        if matches!(target, Some(ItemKey::MapAdded(_))) {
            match self
                .use_quest_tool_object(actor, command, &intent, source, target)
                .await
            {
                Ok(Some(outcome)) => return Some(outcome),
                Ok(None) => {}
                Err(()) => return None,
            }
        }
        if let Some(outcome) = self
            .use_shared_callback_handle(actor, command, source, target, Some(&intent))
            .await
        {
            return Some(outcome);
        }
        match self
            .use_dispenser(actor, command, &intent, source, target)
            .await
        {
            Ok(Some(outcome)) => return Some(outcome),
            Ok(None) => {}
            Err(()) => return None,
        }
        match self
            .use_skinning(actor, command, &intent, source, target)
            .await
        {
            Ok(Some(outcome)) => return Some(outcome),
            Ok(None) => {}
            Err(()) => return None,
        }
        match self
            .use_planting(actor, command, &intent, source, target)
            .await
        {
            Ok(Some(outcome)) => return Some(outcome),
            Ok(None) => {}
            Err(()) => return None,
        }
        self.mark_use_receipt(command, Some(super::session_ingress::UseReceipt::Craft));
        if let Some(result) = self
            .use_enchanting(actor, command, &intent, source, target)
            .await
        {
            return result;
        }
        self.mark_use_receipt(command, None);
        match self
            .use_soulpit_obelisk(actor, command, &intent, source, target)
            .await
        {
            Ok(Some(outcome)) => return Some(outcome),
            Ok(None) => {}
            Err(()) => return None,
        }
        match self
            .use_soul_core(actor, command, &intent, source, target)
            .await
        {
            Ok(Some(outcome)) => return Some(outcome),
            Ok(None) => {}
            Err(()) => return None,
        }
        self.mark_use_receipt(command, None);
        match self
            .use_rope_tool(actor, command, &intent, source, target)
            .await
        {
            Ok(Some(outcome)) => return Some(outcome),
            Ok(None) => {}
            Err(rope::RopeUseError::Preflight) => return Some(UseOutcome::rejected()),
            // Still busy after the bounded holder FIFO wait; nothing was committed.
            Err(rope::RopeUseError::HolderBusy(busy)) => {
                super::park_command(busy);
                return None;
            }
            Err(rope::RopeUseError::OutcomeUnknown) => return None,
        }
        match self
            .use_terrain_tool(actor, command, &intent, source, target)
            .await
        {
            Ok(Some(outcome)) => return Some(outcome),
            Ok(None) => {}
            Err(()) => return None,
        }
        self.items()
            .convert(actor, command, intent, source, target)
            .await
    }

    pub(super) async fn credit_fishing_try(
        &self,
        actor: ExactActorRef,
        session: crate::foundation::GameSessionId,
        attempt: &FishingTry,
    ) {
        self.combat()
            .credit_fishing_try(actor, session, attempt)
            .await;
    }
}

#[cfg(test)]
pub(in crate::gameplay_transport) use crate::durability::item_craft::gathering_roll;

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
#[path = "item_craft_crystal_parity_tests.rs"]
mod crystal_parity_tests;
