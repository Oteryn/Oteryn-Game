//! A carried item used on a creature of a running boss fight. The fight checks its row's
//! rules and keeps the place of the use; the item is then taken by the durable owner with no
//! runtime lock held, and only a taken item runs the rules.
use super::*;
use crate::durability::{
    DurabilityError,
    consume_transform::{ConsumeTransformFences, ConsumeTransformRequest, ENCOUNTER_ITEM_RECIPE},
};
use crate::gameplay_transport::encounter_phases::{ItemAnswer, ItemOffer, Registry, base_vocation};
use crate::gameplay_transport::{item_ref_admission::NativeItemWeights, item_view::ItemKey};
use oteryn_protocol_oteryn::world_object::{UseIntent, UseTarget, encode_item_use_intent};

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(in crate::gameplay_transport) async fn use_fight_item(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        intent: &UseIntent,
        selected: Option<ItemKey>,
    ) -> Result<Option<UseOutcome>, ()> {
        let (Some(target), Some(item_fence), Some(native)) = (
            intent.use_with,
            command.item_fence,
            self.active_generation
                .and_then(|active| active.native_gameplay()),
        ) else {
            return Ok(None);
        };
        let player = (actor, command.game_session_id);
        // Most uses end here, after one look into memory.
        let Some((creature, wanted)) = ({
            let runtime = self.runtime.lock().await;
            let states = self.states.spell_states.lock().await;
            states
                .encounter_phases
                .wanted_items(&runtime, player, target)
        }) else {
            return Ok(None);
        };
        let index = native.item_index().ok_or(())?;
        // A use by definition names a kind; one that no rule wants is an ordinary use.
        let wanted: Vec<_> = match intent.target {
            UseTarget::ItemByDefinition(kind) => wanted
                .into_iter()
                .filter(|item| index.definition_ref("Item", item, "definition-r1") == Some(kind))
                .collect(),
            UseTarget::Item(_) => wanted,
            _ => return Ok(None),
        };
        if wanted.is_empty() {
            return Ok(None);
        }
        let wire = encode_item_use_intent(intent).map_err(|_| ())?;
        let cause = CommandRef::new(
            command.game_session_id,
            CommandId::new(command.command_id).map_err(|_| ())?,
        );
        let answer = |disposition| {
            Ok(Some(UseOutcome {
                disposition,
                ..UseOutcome::rejected()
            }))
        };
        let Some(permit) = self.optional_spell_lane_permit().await else {
            return answer(UseDisposition::Rejected);
        };
        let inventory = self
            .root
            .read_item_use_inventory(self.character, self.holder, item_fence)
            .await
            .map_err(|_| ())?;
        let source = inventory
            .backpack
            .iter()
            .flat_map(|container| &container.entries)
            .chain(inventory.nested.iter().map(|(_, entry)| entry))
            .map(|entry| &entry.item)
            .find_map(|item| {
                let instance = item.item_instance_id;
                if matches!(intent.target, UseTarget::Item(_))
                    && selected != Some(ItemKey::Instance(instance))
                {
                    return None;
                }
                wanted
                    .iter()
                    .copied()
                    .find(|key| *key == item.definition.production_key)
                    .map(|key| (instance, key))
            });
        let Some((source, item)) = source else {
            // A repeated command whose item is already spent settles from its receipt.
            let receipt = self
                .root
                .read_consume_transform_receipt(self.character, item_fence, cause, wire)
                .await
                .map_err(|_| ())?;
            return match receipt {
                Some(receipt) if receipt.recipe.as_deref() == Some(ENCOUNTER_ITEM_RECIPE) => {
                    self.settle_fight_item(cause, true).await;
                    answer(UseDisposition::Committed)
                }
                _ => Ok(None),
            };
        };
        if !self
            .states
            .player_trades
            .physical(command.game_session_id, Some(source))
        {
            return answer(UseDisposition::Rejected);
        }
        let offered = {
            let runtime = self.runtime.lock().await;
            let states = self.states.spell_states.lock().await;
            let (Ok(from), Ok(to)) = (
                runtime.read_actor_position(actor),
                runtime.read_actor_position(creature),
            ) else {
                return answer(UseDisposition::NoTarget);
            };
            let (from, to) = (from.position(), to.position());
            if states.is_dead(actor) {
                return answer(UseDisposition::Rejected);
            }
            if from.floor != to.floor || from.x.abs_diff(to.x) > 1 || from.y.abs_diff(to.y) > 1 {
                return answer(UseDisposition::TooFar);
            }
            let vocation = states
                .get(&runtime, actor, command.game_session_id)
                .and_then(|state| base_vocation(state.character_facts().vocation));
            Registry::offer_item(
                &states,
                &runtime,
                &ItemOffer {
                    player,
                    creature,
                    item,
                    vocation,
                    command: cause,
                    now_us: self.owner_now().get(),
                },
            )
        };
        match offered {
            None => return Ok(None),
            Some(ItemAnswer::Refused(text)) => {
                if let Some(text) = text {
                    self.states
                        .chat
                        .push_quest_feedback(command.game_session_id, text);
                }
                return answer(UseDisposition::Rejected);
            }
            Some(ItemAnswer::Claimed) => {}
        }
        let taken = self
            .root
            .use_encounter_item(
                ConsumeTransformFences {
                    permit: &permit,
                    recovery: self.character,
                    node: self.holder,
                    item: item_fence,
                },
                ConsumeTransformRequest {
                    command: cause,
                    source,
                    target: None,
                    intent: wire,
                },
                item,
                native,
                &NativeItemWeights(native).for_admission(self),
            )
            .await;
        match taken {
            Ok(Some(result)) => {
                let committed = result.disposition == UseDisposition::Committed;
                self.settle_fight_item(cause, committed).await;
                answer(result.disposition)
            }
            // The claim stays: the repeated command finds out whether the item is gone.
            Err(DurabilityError::CommitOutcomeUnknown) => Err(()),
            Ok(None) => {
                self.settle_fight_item(cause, false).await;
                answer(UseDisposition::Rejected)
            }
            Err(_) => {
                self.settle_fight_item(cause, false).await;
                Err(())
            }
        }
    }

    async fn settle_fight_item(&self, command: CommandRef, taken: bool) {
        self.states
            .spell_states
            .lock()
            .await
            .encounter_phases
            .settle_item(command, taken);
    }
}
