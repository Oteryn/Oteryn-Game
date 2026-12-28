//! REWARD-CHEST-WIRE-1: carried reward containers use CRAFT-1's fenced consume/mint owner.
//! Outer None delegates an ordinary item; inner None is an unknown outcome.

use crate::durability::item_craft::{
    BLUE_PRESENT, EventContainerReplaySource, ItemCraftRequest, RED_CHRISTMAS_BUNDLE,
    REWARD_BAG_INSTANCE_INTENT_TAG,
};
use crate::durability::item_use::ItemUseError;
use crate::foundation::{CommandId, CommandRef, ExactActorRef};
use crate::gameplay_transport::host::{ItemsHost, ItemsOwner};
use oteryn_gameplay_dispatch_core::gameplay_transport::connection::{UseCommand, UseOutcome};
use oteryn_gameplay_dispatch_core::gameplay_transport::item_ref_admission::NativeItemWeights;
use oteryn_gameplay_dispatch_core::gameplay_transport::item_view::ItemKey;
use oteryn_gameplay_dispatch_core::gameplay_transport::session_ingress::pending_use::UseReceipt;
use oteryn_gameplay_items::reward_bag::event_containers::legacy_conversion_rule;
use oteryn_gameplay_items::reward_bag::is_reward_bag;
use oteryn_protocol_oteryn::world_object::{UseDisposition, UseIntent, encode_item_use_intent};

impl<H: ItemsHost> ItemsOwner<'_, '_, '_, '_, H> {
    /// W19 binds the original client USE bytes before the handle can retire.
    /// This is an adapter to the existing craft owner, including its exact replay.
    #[allow(clippy::result_unit_err)]
    pub async fn use_reward_bag_intent(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        intent: &UseIntent,
        source: Option<ItemKey>,
        legacy_binding: Option<[u8; 16]>,
    ) -> Result<Option<UseOutcome>, ()> {
        let Some(fence) = command.item_fence else {
            return Ok(None);
        };
        let command_ref = CommandRef::new(
            command.game_session_id,
            CommandId::new(command.command_id).map_err(|_| ())?,
        );
        if oteryn_gameplay_dispatch_core::gameplay_transport::use_admission::rules_out(
            command,
            source,
            |definition| {
                let key = &definition.production_key;
                legacy_conversion_rule(key).is_some()
                    || key == RED_CHRISTMAS_BUNDLE
                    || key == BLUE_PRESENT
            },
        ) {
            return Ok(None);
        }
        let encoded = encode_item_use_intent(intent).map_err(|_| ())?;
        let historical =
            if oteryn_gameplay_dispatch_core::gameplay_transport::use_admission::is_fresh(command) {
                None
            } else {
                match self
                    .root
                    .read_event_container_command_source(self.character, fence, command_ref)
                    .await
                {
                    Ok(historical) => historical,
                    Err(error) => {
                        oteryn_gameplay_dispatch_core::gameplay_transport::command_write::record_prewrite_read_error(&error);
                        return Ok(Some(UseOutcome::rejected()));
                    }
                }
            };
        if let Some(EventContainerReplaySource::LegacyBluePresent(id)) = historical {
            let plain_use = intent.use_with.is_none()
                && intent.use_with_map_item.is_none()
                && intent.use_with_position.is_none();
            let proved =
                legacy_binding == Some(id) && source.is_none_or(|key| key == ItemKey::Instance(id));
            if !plain_use || !proved {
                return Ok(Some(UseOutcome::rejected()));
            }
            return match self
                .use_reward_bag_request(
                    actor,
                    command,
                    id,
                    [REWARD_BAG_INSTANCE_INTENT_TAG, id.as_slice()].concat(),
                    UseReceipt::RewardBag(id),
                )
                .await
            {
                Some(Some(outcome)) => Ok(Some(outcome)),
                Some(None) => Err(()),
                None => Ok(Some(UseOutcome::rejected())),
            };
        }
        // The existing item-completion route reconciles instance-tagged receipts.
        if matches!(historical, Some(EventContainerReplaySource::InstanceTagged)) {
            return Ok(None);
        }
        let id = if let Some(EventContainerReplaySource::Wire(id)) = historical {
            id
        } else {
            let Some(ItemKey::Instance(id)) = source else {
                return Ok(None);
            };
            let inventory = match self.use_inventory(fence).await {
                Ok(inventory) => inventory,
                Err(ItemUseError::Unavailable(error)) => {
                    oteryn_gameplay_dispatch_core::gameplay_transport::command_write::record_prewrite_read_error(&error);
                    return Ok(Some(UseOutcome::rejected()));
                }
                Err(_) => return Ok(Some(UseOutcome::rejected())),
            };
            let carried = inventory
                .backpack
                .iter()
                .flat_map(|bag| &bag.entries)
                .map(|entry| (entry, false))
                .chain(inventory.nested.iter().map(|(_, entry)| (entry, true)))
                .find(|(entry, _)| entry.item.item_instance_id == id);
            // SP04 owns ordinary carried Blue Present USE. Only the qualified
            // bundle Ground extension needs the original wire intent here.
            if !carried.is_some_and(|(entry, nested)| {
                let key = &entry.item.definition.production_key;
                legacy_conversion_rule(key).is_some()
                    || (nested && key == RED_CHRISTMAS_BUNDLE)
                    || (key == BLUE_PRESENT
                        && self.bundle_map().is_some()
                        && self.rooms().gate_ground_item_action().is_some())
            }) {
                return Ok(None);
            }
            if intent.use_with.is_some()
                || intent.use_with_map_item.is_some()
                || intent.use_with_position.is_some()
            {
                return Ok(Some(UseOutcome {
                    disposition: UseDisposition::NothingToUse,
                    ..UseOutcome::rejected()
                }));
            }
            id
        };
        match self
            .use_reward_bag_request(actor, command, id, encoded, UseReceipt::Craft)
            .await
        {
            Some(Some(outcome)) => Ok(Some(outcome)),
            Some(None) => Err(()),
            None => Ok(None),
        }
    }

    pub async fn use_reward_bag(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        item: ItemKey,
    ) -> Option<Option<UseOutcome>> {
        let ItemKey::Instance(id) = item else {
            return None;
        };
        self.use_reward_bag_request(
            actor,
            command,
            id,
            [REWARD_BAG_INSTANCE_INTENT_TAG, id.as_slice()].concat(),
            UseReceipt::RewardBag(id),
        )
        .await
    }

    /// Replay precedes inventory, liveness and trade reads. Fresh writes recheck the
    /// source through the same generation-fenced craft transaction as legacy bags.
    pub async fn use_reward_bag_request(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        id: [u8; 16],
        intent: Vec<u8>,
        receipt: UseReceipt,
    ) -> Option<Option<UseOutcome>> {
        let native = self.active_generation?.native_gameplay()?;
        let fence = command.item_fence?;
        if oteryn_gameplay_dispatch_core::gameplay_transport::use_admission::rules_out(
            command,
            Some(ItemKey::Instance(id)),
            |definition| is_reward_bag(&definition.production_key),
        ) {
            return None;
        }
        let outcome = |disposition| {
            Some(Some(UseOutcome {
                disposition,
                ..UseOutcome::rejected()
            }))
        };
        let Ok(command_id) = CommandId::new(command.command_id) else {
            return outcome(UseDisposition::Rejected);
        };
        let permit = match self.host.spell_lane_permit().await {
            Ok(permit) => permit,
            Err(error) => {
                oteryn_gameplay_dispatch_core::gameplay_transport::command_write::record_prewrite_read_error(&error);
                return outcome(UseDisposition::Rejected);
            }
        };
        let request = ItemCraftRequest {
            command: CommandRef::new(command.game_session_id, command_id),
            source: id,
            tool: None,
            ingredient: None,
            gathering: None,
            enchanting: None,
            station: None,
            intent,
        };
        let content = NativeItemWeights(native).for_admission(&self.0);
        match self
            .root
            .craft_item(
                &permit,
                self.character,
                self.holder,
                fence,
                request.clone(),
                native,
                &content,
                true,
            )
            .await
        {
            Ok(Some(result)) => return outcome(result),
            Ok(None) => {}
            Err(error) => {
                oteryn_gameplay_dispatch_core::gameplay_transport::command_write::record_prewrite_read_error(&error);
                return outcome(UseDisposition::Rejected);
            }
        }
        let inventory = match self.use_inventory(fence).await {
            Ok(inventory) => inventory,
            Err(ItemUseError::Unavailable(error)) => {
                oteryn_gameplay_dispatch_core::gameplay_transport::command_write::record_prewrite_read_error(&error);
                return outcome(UseDisposition::Rejected);
            }
            Err(_) => return outcome(UseDisposition::Rejected),
        };
        let carried = inventory
            .backpack
            .iter()
            .flat_map(|bag| &bag.entries)
            .chain(inventory.nested.iter().map(|(_, entry)| entry))
            .find(|entry| entry.item.item_instance_id == id)?;
        if !is_reward_bag(&carried.item.definition.production_key) {
            return None;
        }
        let drop = {
            let runtime = self.runtime.lock().await;
            let states = self.states.spell_states.lock().await;
            if states.is_dead(actor) || !states.spell_idle(&runtime, actor, command.game_session_id)
            {
                return outcome(UseDisposition::Rejected);
            }
            if carried.item.definition.production_key == BLUE_PRESENT {
                self.blue_present_drop_tile(&runtime, actor, fence)
            } else {
                None
            }
        };
        if !self
            .states
            .player_trades
            .physical(command.game_session_id, Some(id))
        {
            return outcome(UseDisposition::Rejected);
        }
        // Retain the exact craft binding before the carried source can be consumed.
        self.mark_use_receipt(command, Some(receipt));
        // If the acknowledgement is lost after COMMIT, the next map read still
        // rebuilds its overlay and the craft receipt owns the exact retry.
        let _ground_change =
            oteryn_gameplay_dispatch_core::gameplay_transport::loop_move::GroundChange(
                drop.as_ref().map(|_| &self.states.loop_ground),
            );
        let write = async {
            if let Some(drop) = &drop {
                self.root
                    .craft_blue_present(
                        (&permit, self.character, self.holder),
                        fence,
                        request,
                        native,
                        &content,
                        drop,
                    )
                    .await
            } else {
                self.root
                    .craft_item(
                        &permit,
                        self.character,
                        self.holder,
                        fence,
                        request,
                        native,
                        &content,
                        false,
                    )
                    .await
            }
        };
        #[cfg(any(test, feature = "test-support"))]
        let write = crate::gameplay_transport::item_craft::test_event_craft_writer(write);
        let result = write.await;
        // A refused checkout issued nothing: the same command waits for the holder.
        if let Err(error) = &result
            && let Some(busy) =
                oteryn_gameplay_dispatch_core::gameplay_transport::checkout_outcome(error)
        {
            oteryn_gameplay_dispatch_core::gameplay_transport::park_command(busy);
            return outcome(UseDisposition::Rejected);
        }
        match result {
            Ok(Some(result)) => outcome(result),
            Err(
                crate::durability::DurabilityError::CommitRejected
                | crate::durability::DurabilityError::CommitTransactionTimeout,
            ) => outcome(UseDisposition::Rejected),
            Ok(None) => Some(None),
            Err(error) => {
                oteryn_gameplay_dispatch_core::gameplay_transport::operator_event(&format!(
                    "event=reward_bag_write_unresolved reason={error}"
                ));
                Some(None)
            }
        }
    }
}
