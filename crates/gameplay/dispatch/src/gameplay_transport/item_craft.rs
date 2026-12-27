//! CRAFT-1: existing bounded USE/use-with → current map station → atomic item owner.

use super::connection::{FreshAdmissionAuthority, UseCommand, UseOutcome};
use super::item_ref_admission::pinned_index;
use super::item_view::{ItemKey, SessionItemView};
use super::{AdmissionRefusal, AdmissionRetryBudget, ComposedFreshAdmission};
#[cfg(test)]
use crate::durability::item_mint::TypedDefinitionRef;
use crate::durability::item_use::ItemUseError;
use crate::foundation::{CommandId, CommandRef, ExactActorRef};
use crate::map::view;
use oteryn_gameplay_progression::hit_training::{FISHING_TRIES_PER_USE, SkillFamily};
use oteryn_protocol_oteryn::world_object::{MapUseTarget, UseDisposition, UseIntent, UseTarget};
use std::sync::atomic::Ordering;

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
pub(super) use oteryn_gameplay_dispatch_items::gameplay_transport::item_craft::retry_item_use_holder;
#[cfg(test)]
use oteryn_gameplay_dispatch_items::gameplay_transport::item_craft::sacred_antler_feedback;
#[cfg(test)]
pub(super) use oteryn_gameplay_dispatch_items::gameplay_transport::item_craft::{
    CRAFT_RECEIPT_BARRIER, FISHING_CHECKOUT_BARRIER, FISHING_CREDIT_ATTEMPTS,
    HARVEST_INITIAL_READ_BARRIER, HOLD_EVENT_CRAFT_HOLDER, STALL_EVENT_CRAFT_COMMIT,
};
#[cfg(test)]
pub(super) use oteryn_gameplay_dispatch_items::gameplay_transport::item_craft::{
    carried_ingredient_action_allowed, dirty_loot_roll,
};
#[cfg(test)]
pub(super) use skinning::FAIL_SKINNING_PROJECTION;
pub(super) mod terrain;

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
        let Some(native) = self
            .active_generation
            .and_then(|generation| generation.native_gameplay())
        else {
            return;
        };
        let mut due = Vec::new();
        {
            let runtime = self.runtime.lock().await;
            let mut states = self.states.spell_states.lock().await;
            if attempt.credited.swap(true, Ordering::Relaxed) {
                return;
            }
            #[cfg(test)]
            let _ = FISHING_CREDIT_ATTEMPTS.try_with(|count| count.set(count.get() + 1));
            super::attack::skill_training::train_hit(
                &mut states,
                &runtime,
                native.training_formula(),
                actor,
                session,
                SkillFamily::Fishing,
                attempt.at.max(self.owner_now().get()),
                |_| FISHING_TRIES_PER_USE,
                &mut due,
            );
        }
        self.save_trained_levels(due).await;
    }
}

#[cfg(test)]
pub(in crate::gameplay_transport) use crate::durability::item_craft::gathering_roll;

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
#[path = "item_craft_crystal_parity_tests.rs"]
mod crystal_parity_tests;
