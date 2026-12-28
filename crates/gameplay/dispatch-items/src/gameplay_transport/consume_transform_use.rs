//! Production USE routes for carried conversions and lottery tickets.

use crate::durability::consume_transform::ConsumeTransformRequest;
use crate::foundation::{CommandId, CommandRef, ExactActorRef};
use crate::gameplay_transport::host::{ItemsHost, ItemsOwner};
use oteryn_gameplay_dispatch_core::gameplay_transport::connection::{UseCommand, UseOutcome};
use oteryn_gameplay_dispatch_core::gameplay_transport::item_ref_admission::NativeItemWeights;
use oteryn_gameplay_dispatch_core::gameplay_transport::item_view::ItemKey;
use oteryn_gameplay_items::novelty_items::{
    NoveltyEffects, is_quest_recipe_target, is_repair_tool,
};
use oteryn_protocol_oteryn::world_object::{UseDisposition, UseIntent};

#[cfg(any(test, feature = "test-support"))]
tokio::task_local! {
    pub static CONSUME_TRANSFORM_LOST_ACK: ();
}

impl<H: ItemsHost> ItemsOwner<'_, '_, '_, '_, H> {
    #[allow(clippy::result_unit_err)]
    pub async fn use_consume_transform(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        intent: UseIntent,
        source: Option<ItemKey>,
        target: Option<ItemKey>,
    ) -> Result<Option<UseOutcome>, ()> {
        let Some(native) = self
            .active_generation
            .and_then(|active| active.native_gameplay())
        else {
            return Ok(None);
        };
        let Some(fence) = command.item_fence else {
            return Ok(None);
        };
        let Some(command_id) = CommandId::new(command.command_id).ok() else {
            return Ok(None);
        };
        let Some(permit) = self.host.optional_spell_lane_permit().await else {
            oteryn_gameplay_dispatch_core::gameplay_transport::command_write::record_read_failed();
            return Ok(Some(UseOutcome::rejected()));
        };
        let mut request = ConsumeTransformRequest {
            command: CommandRef::new(command.game_session_id, command_id),
            source: [0; 16],
            target: None,
            intent: match oteryn_protocol_oteryn::world_object::encode_item_use_intent(&intent) {
                Ok(intent) => intent,
                Err(_) => return Ok(None),
            },
        };
        self.mark_use_receipt(
            command,
            Some(oteryn_gameplay_dispatch_core::gameplay_transport::session_ingress::pending_use::UseReceipt::ConsumeTransform(
                request.intent.clone(),
            )),
        );
        let outcome = |disposition| UseOutcome {
            disposition,
            ..UseOutcome::rejected()
        };
        let content = NativeItemWeights(native).for_admission(&self.0);
        match self
            .root
            .consume_transform(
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
            Ok(Some(result)) => {
                self.complete_consumable(command, result);
                return Ok(Some(outcome(result)));
            }
            Ok(None) => self.mark_use_receipt(command, None),
            Err(_) => {
                self.mark_use_receipt(command, None);
                oteryn_gameplay_dispatch_core::gameplay_transport::command_write::record_read_failed();
                return Ok(Some(outcome(UseDisposition::Rejected)));
            }
        }
        // A receipt outlives both input instances and their session view handles.
        let (Some(ItemKey::Instance(source_id)), Some(ItemKey::Instance(target_id))) =
            (source, target)
        else {
            return Ok(None);
        };
        let Ok(inventory) = self.use_inventory(fence).await else {
            // The history probe above returned a definite miss and cleared its
            // speculative owner.  No writer has run for this fresh request, so
            // an inventory read failure is a terminal refusal, not an
            // acknowledgement-ambiguous mutation.
            oteryn_gameplay_dispatch_core::gameplay_transport::command_write::record_read_failed();
            return Ok(Some(outcome(UseDisposition::Rejected)));
        };
        let Some(backpack) = inventory.backpack.as_ref() else {
            return Ok(None);
        };
        let direct = backpack
            .entries
            .iter()
            .find(|entry| entry.item.item_instance_id == source_id);
        let Some(source_entry) = direct.or_else(|| {
            inventory
                .nested
                .iter()
                .find_map(|(_, entry)| (entry.item.item_instance_id == source_id).then_some(entry))
        }) else {
            return Ok(None);
        };
        let key = &source_entry.item.definition.production_key;
        if oteryn_gameplay_items::talisman::recipe(key).is_some()
            || oteryn_gameplay_items::item_cosmetics::rule(key)
                .is_some_and(|rule| rule.target_item_id.is_some())
        {
            request.source = source_id;
            request.target = Some(target_id);
        } else if direct.is_some()
            && (key == TRANSFORMS.rust_remover || is_repair_tool(key))
            && !backpack
                .entries
                .iter()
                .chain(inventory.nested.iter().map(|(_, entry)| entry))
                .any(|entry| {
                    entry.item.item_instance_id == target_id
                        && is_quest_recipe_target(&entry.item.definition.production_key)
                })
        {
            request.source = target_id;
            request.target = Some(source_id);
        } else {
            return Ok(None);
        }
        {
            let runtime = self.runtime.lock().await;
            let states = self.states.spell_states.lock().await;
            if states.is_dead(actor) || !states.spell_idle(&runtime, actor, command.game_session_id)
            {
                return Ok(Some(outcome(UseDisposition::Rejected)));
            }
        }
        if !self
            .states
            .player_trades
            .physical(command.game_session_id, Some(source_id))
            || !self
                .states
                .player_trades
                .physical(command.game_session_id, Some(target_id))
        {
            return Ok(Some(outcome(UseDisposition::Rejected)));
        }
        self.mark_use_receipt(
            command,
            Some(oteryn_gameplay_dispatch_core::gameplay_transport::session_ingress::pending_use::UseReceipt::ConsumeTransform(
                request.intent.clone(),
            )),
        );
        let result = self.root.consume_transform_detailed(
            &permit,
            self.character,
            self.holder,
            fence,
            request,
            native,
            &content,
            false,
        );
        #[cfg(any(test, feature = "test-support"))]
        let result =
            oteryn_gameplay_dispatch_core::gameplay_transport::command_write::test_use_writer(
                result,
            );
        let result = match result.await {
            Ok(Some(result)) => result,
            Ok(None) => {
                self.complete_consumable(command, UseDisposition::Rejected);
                return Ok(Some(outcome(UseDisposition::Rejected)));
            }
            Err(error) => {
                if oteryn_gameplay_dispatch_core::gameplay_transport::command_write::record_use_error(&error) {
                    return Err(());
                }
                self.complete_consumable(command, UseDisposition::Rejected);
                return Ok(Some(outcome(UseDisposition::Rejected)));
            }
        };
        #[cfg(any(test, feature = "test-support"))]
        if result.fresh && CONSUME_TRANSFORM_LOST_ACK.try_with(|()| ()).is_ok() {
            oteryn_gameplay_dispatch_core::gameplay_transport::command_write::record_unresolved();
            return Err(());
        }
        self.complete_consumable(command, result.disposition);
        if result.fresh
            && result.disposition == UseDisposition::Committed
            && let Some(feedback) = result
                .effects
                .get("talisman_feedback")
                .or_else(|| {
                    result
                        .effects
                        .get("cosmetic")
                        .and_then(|effect| effect.get("feedback"))
                })
                .and_then(serde_json::Value::as_str)
        {
            self.states
                .chat
                .push_quest_feedback(command.game_session_id, feedback);
        }
        if result.fresh
            && result.disposition == UseDisposition::Committed
            && let Ok(effects) = serde_json::from_value::<NoveltyEffects>(result.effects)
            && is_repair_tool(&format!("oteryn:item.tibia.i{}", effects.source_item_id))
        {
            let (runtime, mut states) =
                oteryn_gameplay_dispatch_core::gameplay_transport::lock_runtime_and_spell_states(
                    &self.runtime,
                    &self.states.spell_states,
                )
                .await;
            if let Ok(Some((positioned, at))) =
                runtime.positioned_player_for_session(command.game_session_id)
                && positioned == actor
            {
                states.publish_novelty_visuals(&runtime, actor, at.position(), &effects);
                self.states.chat.publish_item_speech(
                    &runtime,
                    actor,
                    command.game_session_id,
                    &effects,
                );
            }
        }
        Ok(Some(outcome(result.disposition)))
    }

    pub async fn use_lottery_ticket(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        item: ItemKey,
    ) -> Option<Option<UseOutcome>> {
        let ItemKey::Instance(id) = item else {
            return None;
        };
        let native = self.active_generation?.native_gameplay()?;
        let fence = command.item_fence?;
        if oteryn_gameplay_dispatch_core::gameplay_transport::use_admission::rules_out(
            command,
            Some(item),
            |definition| {
                TRANSFORMS
                    .tickets
                    .contains(&definition.production_key.as_str())
            },
        ) {
            return None;
        }
        let backpack = self
            .root
            .read_character_backpack(self.character, fence.character_id)
            .await
            .ok()??;
        let carried = backpack
            .entries
            .iter()
            .find(|entry| entry.item.item_instance_id == id);
        if carried.is_some_and(|entry| {
            !TRANSFORMS
                .tickets
                .contains(&entry.item.definition.production_key.as_str())
        }) {
            return None;
        }
        let outcome = |disposition| {
            self.complete_consumable(command, disposition);
            Some(Some(UseOutcome {
                disposition,
                ..UseOutcome::rejected()
            }))
        };
        let command_id = CommandId::new(command.command_id).ok()?;
        let permit = self.host.optional_spell_lane_permit().await?;
        let request = ConsumeTransformRequest {
            command: CommandRef::new(command.game_session_id, command_id),
            source: id,
            target: None,
            intent: [b"oteryn:lottery-ticket-use:v1".as_slice(), id.as_slice()].concat(),
        };
        self.mark_use_receipt(
            command,
            Some(oteryn_gameplay_dispatch_core::gameplay_transport::session_ingress::pending_use::UseReceipt::ConsumeTransform(
                request.intent.clone(),
            )),
        );
        let content = NativeItemWeights(native).for_admission(&self.0);
        match self
            .root
            .consume_transform(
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
            Ok(None) if carried.is_none() => {
                self.mark_use_receipt(command, None);
                return None;
            }
            Ok(None) => {}
            Err(_) => {
                self.mark_use_receipt(command, None);
                oteryn_gameplay_dispatch_core::gameplay_transport::command_write::record_read_failed();
                return outcome(UseDisposition::Rejected);
            }
        }
        {
            let runtime = self.runtime.lock().await;
            let states = self.states.spell_states.lock().await;
            if states.is_dead(actor) || !states.spell_idle(&runtime, actor, command.game_session_id)
            {
                return outcome(UseDisposition::Rejected);
            }
        }
        if !self
            .states
            .player_trades
            .physical(command.game_session_id, Some(id))
        {
            return outcome(UseDisposition::Rejected);
        }
        match self
            .root
            .consume_transform_detailed(
                &permit,
                self.character,
                self.holder,
                fence,
                request.clone(),
                native,
                &content,
                false,
            )
            .await
        {
            Ok(Some(result)) => {
                #[cfg(any(test, feature = "test-support"))]
                if result.fresh && CONSUME_TRANSFORM_LOST_ACK.try_with(|()| ()).is_ok() {
                    oteryn_gameplay_dispatch_core::gameplay_transport::command_write::record_unresolved();
                    return Some(None);
                }
                // Publish before demonic-blood presentation can await actor locks.
                let terminal = outcome(result.disposition);
                if result.fresh
                    && result.recipe.as_deref() == Some("oteryn:potion.demonic-blood.v1")
                {
                    let runtime = self.runtime.lock().await;
                    let mut states = self.states.spell_states.lock().await;
                    if let Ok(Some((positioned, current))) =
                        runtime.positioned_player_for_session(command.game_session_id)
                        && positioned == actor
                    {
                        states.sounds.record_item_effect(
                            &runtime,
                            actor,
                            current.position(),
                            1,
                            false,
                        );
                    }
                }
                terminal
            }
            Ok(None) => outcome(UseDisposition::Rejected),
            Err(error) => {
                if oteryn_gameplay_dispatch_core::gameplay_transport::command_write::record_use_error(&error) {
                    Some(None)
                } else {
                    outcome(UseDisposition::Rejected)
                }
            }
        }
    }
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TransformsContent {
    pub rust_remover: &'static str,
    #[serde(borrow)]
    pub tickets: Vec<&'static str>,
}

// Invalid embedded content is a build defect.
#[allow(clippy::expect_used)]
pub static TRANSFORMS: std::sync::LazyLock<TransformsContent> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../content/items/consume-transforms.json"
    ))
    .expect("invalid items/consume-transforms content")
});

#[test]
pub fn load_transforms_content() {
    assert!(!TRANSFORMS.rust_remover.is_empty());
}
