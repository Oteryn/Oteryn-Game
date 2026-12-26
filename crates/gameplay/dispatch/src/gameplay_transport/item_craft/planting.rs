//! W19b seed USE stays on the ordinary craft / consume-transform path.
use super::*;
use crate::durability::consume_transform::ConsumeTransformRequest;
use crate::durability::consume_transform::ConsumeTransformResult;
use crate::foundation::{GameSessionId, MovementLocalPosition};
use oteryn_gameplay_items::event_planting::{self as rules, SeedTrigger};
use oteryn_gameplay_items::novelty_items::{NoveltyEffects, WATERING_CAN, is_flower_pot};

/// Whether the seed or the can acts on this pot.
fn acts_on(can: bool, pot: &str) -> bool {
    if can {
        return is_flower_pot(pot);
    }
    pot.strip_prefix("oteryn:item.tibia.i")
        .and_then(|id| id.parse().ok())
        .and_then(|id| rules::seed_action(rules::ICE_FLOWER_SEEDS, id, SeedTrigger::Use))
        .is_some()
}

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn use_planting(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        intent: &UseIntent,
        source: Option<ItemKey>,
        target: Option<ItemKey>,
    ) -> Result<Option<UseOutcome>, ()> {
        let Some(fence) = command.item_fence else {
            return Ok(None);
        };
        let Some(native) = self
            .active_generation
            .and_then(crate::content::ActiveGeneration::native_gameplay)
        else {
            return Ok(None);
        };
        let outcome = |disposition| {
            Some(UseOutcome {
                disposition,
                ..UseOutcome::rejected()
            })
        };
        let permit = match self.spell_lane_permit().await {
            Ok(permit) => permit,
            Err(crate::durability::DurabilityError::HolderBusy(busy)) => {
                crate::gameplay_transport::park_command(busy);
                return Ok(None);
            }
            Err(_) => return Ok(outcome(UseDisposition::Rejected)),
        };
        let mut request = ConsumeTransformRequest {
            command: CommandRef::new(
                command.game_session_id,
                CommandId::new(command.command_id).map_err(|_| ())?,
            ),
            source: [0; 16],
            target: None,
            intent: oteryn_protocol_oteryn::world_object::encode_item_use_intent(intent)
                .map_err(|_| ())?,
        };
        let weights = NativeItemWeights(native).for_admission(self);
        {
            let states = self.states.spell_states.lock().await;
            if let Some(memo) = states.pending_item_effects.iter().find(|memo| {
                memo.actor == actor
                    && memo.request.command == request.command
                    && memo.request.intent == request.intent
            }) {
                request.source = memo.request.source;
                request.target = memo.request.target;
            }
        }
        // An exact historical use is answered before its consumed seed/pot handles resolve.
        match self
            .root
            .consume_transform_detailed(
                &permit,
                self.character,
                self.holder,
                fence,
                request.clone(),
                native,
                &weights,
                true,
            )
            .await
        {
            Err(_) => return Ok(outcome(UseDisposition::Rejected)),
            Ok(Some(result)) => {
                if result
                    .recipe
                    .as_deref()
                    .is_some_and(|recipe| recipe.starts_with("oteryn:planting."))
                {
                    return Ok(outcome(result.disposition));
                }
                return self
                    .finish_novelty_item(actor, &request, result)
                    .await
                    .map(Some);
            }
            Ok(None) => {}
        }
        let Some(ItemKey::Instance(seed)) = source else {
            return Ok(None);
        };
        let inventory = match self
            .root
            .read_item_use_inventory(self.character, self.holder, fence)
            .await
        {
            Ok(inventory) => inventory,
            Err(_) => return Ok(outcome(UseDisposition::Rejected)),
        };
        let entries = inventory
            .backpack
            .iter()
            .flat_map(|bag| bag.entries.iter().map(|entry| &entry.item))
            .chain(inventory.nested.iter().map(|(_, entry)| &entry.item));
        let Some(source) = entries.clone().find(|entry| entry.item_instance_id == seed) else {
            return Ok(None);
        };
        let source_key = &source.definition.production_key;
        let can = source_key == WATERING_CAN;
        static ICE_FLOWER_SEEDS: std::sync::LazyLock<String> =
            std::sync::LazyLock::new(|| format!("oteryn:item.tibia.i{}", rules::ICE_FLOWER_SEEDS));
        if !can && source_key != &*ICE_FLOWER_SEEDS {
            return Ok(None);
        }
        let Some(ItemKey::Instance(pot)) = target else {
            return Ok(None);
        };
        request.source = pot;
        request.target = Some(seed);
        let Some(target) = entries.clone().find(|entry| entry.item_instance_id == pot) else {
            return self
                .use_ground_planting(actor, command, &request, &permit, can)
                .await;
        };
        if !acts_on(can, &target.definition.production_key) {
            return Ok(outcome(UseDisposition::NothingToUse));
        }
        if !self
            .states
            .player_trades
            .physical(command.game_session_id, Some(seed))
            || !self
                .states
                .player_trades
                .physical(command.game_session_id, Some(pot))
        {
            return Ok(outcome(UseDisposition::Rejected));
        }
        {
            let runtime = self.runtime.lock().await;
            let states = self.states.spell_states.lock().await;
            if runtime.owner_fence().is_err()
                || !runtime
                    .player_control_facts(actor, command.game_session_id)
                    .is_ok_and(|facts| facts.control_loss.is_none())
                || pinned_index(&runtime, self.active_generation).is_none()
                || states.is_dead(actor)
                || !states.spell_idle(&runtime, actor, command.game_session_id)
            {
                return Ok(outcome(UseDisposition::Rejected));
            }
        }
        request.source = pot;
        request.target = Some(seed);
        let owns_receipt = self.bind_use_receipt_owner(
            command,
            Some(super::super::session_ingress::UseReceipt::Planting(
                request.intent.clone(),
            )),
        );
        let result = self.transform_use_result(
            command,
            self.root
                .consume_transform_detailed(
                    &permit,
                    self.character,
                    self.holder,
                    fence,
                    request,
                    native,
                    &weights,
                    false,
                )
                .await,
        )?;
        if result.is_none() && owns_receipt {
            self.mark_use_receipt(command, None);
        }
        if let Some(result) = result.as_ref().filter(|_| can) {
            self.show_watering(actor, command.game_session_id, result)
                .await?;
        }
        Ok(result.and_then(|result| outcome(result.disposition)))
    }

    /// The donor's text and effect. The text of a pot that needs no water has no receipt.
    async fn show_watering(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        result: &ConsumeTransformResult,
    ) -> Result<(), ()> {
        if let Some(text) = result
            .effects
            .get("refusal")
            .and_then(serde_json::Value::as_str)
        {
            self.states.chat.push_quest_feedback(session, text);
        }
        if !result.fresh || result.disposition != UseDisposition::Committed {
            return Ok(());
        }
        let effects: NoveltyEffects =
            serde_json::from_value(result.effects.clone()).map_err(|_| ())?;
        let (runtime, mut states) = crate::gameplay_transport::lock_runtime_and_spell_states(
            &self.runtime,
            &self.states.spell_states,
        )
        .await;
        if let Some(pot) = &effects.ground {
            let at = MovementLocalPosition {
                x: pot.x,
                y: pot.y,
                floor: pot.floor,
            };
            states.publish_novelty_visuals(&runtime, actor, at, &effects);
        }
        self.states
            .chat
            .publish_item_speech(&runtime, actor, session, &effects);
        Ok(())
    }
}

use crate::durability::spell_owner_commit::SpellLanePermit;

impl ComposedFreshAdmission<'_, '_, '_> {
    async fn use_ground_planting(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        request: &ConsumeTransformRequest,
        permit: &SpellLanePermit,
        can: bool,
    ) -> Result<Option<UseOutcome>, ()> {
        use crate::durability::consume_transform::GroundActionContext;
        let outcome = |disposition| {
            Some(UseOutcome {
                disposition,
                ..UseOutcome::rejected()
            })
        };
        let Some(fence) = command.item_fence else {
            return Ok(None);
        };
        let Some(native) = self
            .active_generation
            .and_then(|active| active.native_gameplay())
        else {
            return Ok(None);
        };
        let Some(seed) = request.target else {
            return Ok(None);
        };
        let source = match self
            .root
            .read_ground_action_source(self.character, fence, request.source)
            .await
        {
            Ok(Some(source)) => source,
            Ok(None) => return Ok(outcome(UseDisposition::StaleState)),
            Err(_) => return Ok(outcome(UseDisposition::Rejected)),
        };
        if !acts_on(can, &source.definition().production_key) {
            return Ok(outcome(UseDisposition::NothingToUse));
        }
        if !self
            .states
            .player_trades
            .physical(command.game_session_id, Some(seed))
            || !self
                .states
                .player_trades
                .physical(command.game_session_id, Some(request.source))
        {
            return Ok(outcome(UseDisposition::Rejected));
        }
        let Some(room) = self.rooms().gate_ground_item_action() else {
            return Ok(outcome(UseDisposition::NotPossible));
        };
        let context = {
            let runtime = self.runtime.lock().await;
            let states = self.states.spell_states.lock().await;
            if states.is_dead(actor)
                || !states.spell_idle(&runtime, actor, command.game_session_id)
                || runtime.owner_fence().is_err()
                || !runtime
                    .player_control_facts(actor, command.game_session_id)
                    .is_ok_and(|facts| facts.control_loss.is_none())
                || pinned_index(&runtime, self.active_generation).is_none()
            {
                return Ok(outcome(UseDisposition::Rejected));
            }
            // Donor POFF remains captured in the receipt. Capability23 has no live
            // consumer; it must not reserve or enqueue an undrainable presentation.
            match GroundActionContext::from_native_owner(
                room,
                &runtime,
                actor,
                command.game_session_id,
                source,
            ) {
                Ok(context) => context,
                Err("ground action source is not adjacent in current scope") => {
                    return Ok(outcome(UseDisposition::TooFar));
                }
                Err(_) => return Ok(outcome(UseDisposition::Rejected)),
            }
        };
        self.mark_use_receipt(
            command,
            Some(super::super::session_ingress::UseReceipt::Planting(
                request.intent.clone(),
            )),
        );
        let receipt = self
            .transform_use_result(
                command,
                self.root
                    .consume_transform_on_ground(
                        permit,
                        self.character,
                        self.holder,
                        fence,
                        request.clone(),
                        native,
                        &NativeItemWeights(native).for_admission(self),
                        &context,
                    )
                    .await,
            )?
            .ok_or(())?;
        if receipt.disposition == UseDisposition::Committed {
            self.states.loop_ground.invalidate();
        }
        if can {
            self.show_watering(actor, command.game_session_id, &receipt)
                .await?;
        }
        Ok(outcome(receipt.disposition))
    }
}
