//! Production USE routes for carried conversions and lottery tickets.
use super::connection::{UseCommand, UseOutcome};
use super::item_ref_admission::NativeItemWeights;
use super::{ComposedFreshAdmission, item_view::ItemKey};
use crate::durability::consume_transform::ConsumeTransformRequest;
use crate::foundation::{CommandId, CommandRef, ExactActorRef};
use oteryn_protocol_oteryn::world_object::{UseDisposition, UseIntent};

const RUST_REMOVER: &str = "oteryn:item.tibia.i9016";
const LOTTERY_TICKET: &str = "oteryn:item.tibia.i5957";

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn use_consume_transform(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        intent: UseIntent,
        source: Option<ItemKey>,
        target: Option<ItemKey>,
    ) -> Option<UseOutcome> {
        let native = self.active_generation?.native_gameplay()?;
        let fence = command.item_fence?;
        let command_id = CommandId::new(command.command_id).ok()?;
        let permit = self.optional_spell_lane_permit().await?;
        let mut request = ConsumeTransformRequest {
            command: CommandRef::new(command.game_session_id, command_id),
            source: [0; 16],
            target: None,
            intent: oteryn_protocol_oteryn::world_object::encode_item_use_intent(&intent).ok()?,
        };
        let outcome = |disposition| UseOutcome {
            disposition,
            ..UseOutcome::rejected()
        };
        let content = NativeItemWeights(native).for_admission(self);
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
            Ok(Some(result)) => return Some(outcome(result)),
            Ok(None) => {}
            Err(_) => {
                super::command_write::record_read_failed();
                return Some(outcome(UseDisposition::Rejected));
            }
        }
        // A receipt outlives both input instances and their session view handles.
        let (ItemKey::Instance(source_id), ItemKey::Instance(target_id)) = (source?, target?)
        else {
            return None;
        };
        let inventory = self
            .root
            .read_item_use_inventory(self.character, self.holder, fence)
            .await;
        let inventory = match inventory {
            Ok(value) => value,
            Err(_) => {
                super::command_write::record_read_failed();
                return Some(outcome(UseDisposition::Rejected));
            }
        };
        let backpack = inventory.backpack.as_ref()?;
        let direct = backpack
            .entries
            .iter()
            .find(|entry| entry.item.item_instance_id == source_id);
        let source_entry = direct.or_else(|| {
            inventory
                .nested
                .iter()
                .find_map(|(_, entry)| (entry.item.item_instance_id == source_id).then_some(entry))
        })?;
        let key = &source_entry.item.definition.production_key;
        if oteryn_gameplay_items::item_cosmetics::rule(key)
            .is_some_and(|rule| rule.target_item_id.is_some())
        {
            request.source = source_id;
            request.target = Some(target_id);
        } else if key == RUST_REMOVER && direct.is_some() {
            request.source = target_id;
            request.target = Some(source_id);
        } else {
            return None;
        }
        {
            let runtime = self.runtime.lock().await;
            let states = self.states.spell_states.lock().await;
            if states.is_dead(actor) || !states.spell_idle(&runtime, actor, command.game_session_id)
            {
                return Some(outcome(UseDisposition::Rejected));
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
            return Some(outcome(UseDisposition::Rejected));
        }
        self.retain_consumable(
            command,
            fence,
            super::item_use::ConsumableReceipt::Transform(request.clone()),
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
        #[cfg(test)]
        let result = super::command_write::test_use_writer(result);
        let result = result.await;
        let result = match result {
            Ok(Some(result)) => result,
            Ok(None) => {
                self.complete_consumable(command, UseDisposition::Rejected);
                return Some(outcome(UseDisposition::Rejected));
            }
            Err(error) => {
                let unknown = super::command_write::record_use_error(&error);
                if !unknown {
                    self.complete_consumable(command, UseDisposition::Rejected);
                }
                return Some(outcome(UseDisposition::Rejected));
            }
        };
        self.complete_consumable(command, result.disposition);
        if result.fresh
            && result.disposition == UseDisposition::Committed
            && let Some(feedback) = result
                .effects
                .get("cosmetic")
                .and_then(|effect| effect.get("feedback"))
                .and_then(serde_json::Value::as_str)
        {
            self.states
                .chat
                .push_quest_feedback(command.game_session_id, feedback);
        }
        Some(outcome(result.disposition))
    }

    pub(super) async fn use_lottery_ticket(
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
            !matches!(
                entry.item.definition.production_key.as_str(),
                LOTTERY_TICKET | "oteryn:item.tibia.i6558"
            )
        }) {
            return None;
        }
        let outcome = |disposition| {
            Some(Some(UseOutcome {
                disposition,
                ..UseOutcome::rejected()
            }))
        };
        let command_id = CommandId::new(command.command_id).ok()?;
        let permit = self.optional_spell_lane_permit().await?;
        let request = ConsumeTransformRequest {
            command: CommandRef::new(command.game_session_id, command_id),
            source: id,
            target: None,
            intent: [b"oteryn:lottery-ticket-use:v1".as_slice(), id.as_slice()].concat(),
        };
        let content = NativeItemWeights(native).for_admission(self);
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
            Ok(None) if carried.is_none() => return None,
            Ok(None) => {}
            Err(_) => return Some(None),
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
                outcome(result.disposition)
            }
            _ => Some(None),
        }
    }
}
