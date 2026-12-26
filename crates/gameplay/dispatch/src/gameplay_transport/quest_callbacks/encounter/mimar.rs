//! Source-bound cannon use and recurring vulnerability in the excavation room.
use super::cannon_window::Charge;
use super::*;
use crate::durability::{
    DurabilityError,
    consume_transform::{ConsumeTransformFences, ConsumeTransformRequest},
};
use crate::gameplay_transport::{item_ref_admission::NativeItemWeights, item_view::ItemKey};
use oteryn_gameplay_quests::quest::make_believe;
use oteryn_protocol_oteryn::world_object::{UseIntent, UseTarget, encode_item_use_intent};

pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::encounter::mimar::Attempt;
use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::encounter::mimar::EXCAVATION;

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(in crate::gameplay_transport) async fn use_mimar_crystal(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        intent: &UseIntent,
        selected: Option<ItemKey>,
    ) -> Result<Option<UseOutcome>, ()> {
        let Some(target) = intent.use_with else {
            return Ok(None);
        };
        let Some(native) = self
            .active_generation
            .and_then(|active| active.native_gameplay())
        else {
            return Ok(None);
        };
        let Some(item_fence) = command.item_fence else {
            return Ok(None);
        };
        let wire = encode_item_use_intent(intent).map_err(|_| ())?;
        let cause = CommandRef::new(
            command.game_session_id,
            CommandId::new(command.command_id).map_err(|_| ())?,
        );
        let reject = |disposition| {
            Ok(Some(UseOutcome {
                disposition,
                ..UseOutcome::rejected()
            }))
        };
        let in_arena = |runtime: &ChannelRuntimeV1| {
            runtime.read_actor_position(actor).ok().filter(|origin| {
                origin.position().floor == EXCAVATION.lower_floor
                    && (EXCAVATION.lower_x.0..=EXCAVATION.lower_x.1).contains(&origin.position().x)
                    && (EXCAVATION.lower_y.0..=EXCAVATION.lower_y.1).contains(&origin.position().y)
            })
        };
        if in_arena(&*self.runtime.lock().await).is_none() {
            return Ok(None);
        }
        let Some(permit) = self.optional_spell_lane_permit().await else {
            return Err(());
        };
        let mut runtime = self.runtime.lock().await;
        let Some(origin) = in_arena(&runtime) else {
            return Ok(None);
        };
        if self.states.spell_states.lock().await.is_dead(actor) {
            return reject(UseDisposition::Rejected);
        }
        let Some(cannon) = runtime
            .visible_entities()
            .creatures
            .iter()
            .find(|entry| {
                entry.actor.placement_identity() == target.identity
                    && entry.generation == target.generation
                    && [make_believe::LEFT_CANNON, make_believe::RIGHT_CANNON]
                        .iter()
                        .any(|key| {
                            runtime.matches_live_creature_identity(entry.actor, key.as_bytes())
                        })
            })
            .map(|entry| entry.actor)
        else {
            return Ok(None);
        };
        let Ok(at) = runtime.read_actor_position(cannon) else {
            return Ok(None);
        };
        if origin.position().x.abs_diff(at.position().x) > 1
            || origin.position().y.abs_diff(at.position().y) > 1
        {
            return reject(UseDisposition::TooFar);
        }
        let read_attempt = |check: &mut dyn FnMut(&mut Attempt) -> Option<()>| {
            let mut visits = self.states.quest_callbacks.encounters.lock().ok()?;
            let entry = visits
                .returns
                .iter_mut()
                .map(|pending| &mut pending.visit)
                .find(|visit| {
                    visit
                        .participants
                        .contains(&(actor, command.game_session_id))
                        && visit
                            .mimar
                            .as_ref()
                            .is_some_and(|attempt| attempt.battery.cannons().contains(&cannon))
                })?;
            check(entry.mimar.as_mut()?)
        };
        let inventory = self
            .root
            .read_item_use_inventory(self.character, self.holder, item_fence)
            .await
            .map_err(|_| ())?;
        let definition = native
            .item_index()
            .and_then(|index| index.definition_ref("Item", EXCAVATION.crystal, "definition-r1"))
            .ok_or(())?;
        let wanted = inventory
            .backpack
            .iter()
            .flat_map(|container| &container.entries)
            .chain(inventory.nested.iter().map(|(_, entry)| entry))
            .map(|entry| &entry.item)
            .find(|item| {
                item.definition.production_key == EXCAVATION.crystal
                    && match intent.target {
                        UseTarget::Item(_) => {
                            selected == Some(ItemKey::Instance(item.item_instance_id))
                        }
                        UseTarget::ItemByDefinition(candidate) => candidate == definition,
                        _ => false,
                    }
            })
            .map(|item| item.item_instance_id);
        // The runtime lock is held across the durable write, so no other load
        // interleaves. A lost outcome keeps no in-memory state: its retry
        // replays the command durably, or settles from the receipt when the
        // last selected Crystal is already spent.
        let recovered = wanted.is_none();
        let result = if let Some(source) = wanted {
            if !self
                .states
                .player_trades
                .physical(command.game_session_id, Some(source))
                || read_attempt(&mut |attempt| {
                    attempt.tick(&mut runtime, self.owner_now().get());
                    (attempt.battery.can_load(cannon)
                        && runtime.contains_live_creature(attempt.boss))
                    .then_some(())
                })
                .is_none()
            {
                return reject(UseDisposition::Rejected);
            }
            let result = self
                .root
                .charge_mimar_cannon(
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
                    target,
                    native,
                    &NativeItemWeights(native).for_admission(self),
                )
                .await;
            match result {
                Ok(Some(result)) => result,
                Err(DurabilityError::CommitOutcomeUnknown) => return Err(()),
                result => {
                    return result
                        .map_err(|_| ())
                        .and_then(|_| reject(UseDisposition::Rejected));
                }
            }
        } else {
            match self
                .root
                .read_consume_transform_receipt(self.character, item_fence, cause, wire)
                .await
                .map_err(|_| ())?
            {
                Some(result)
                    if result.effects.get("cannon")
                        == Some(&serde_json::json!(target.identity))
                        && result
                            .effects
                            .get("generation")
                            .and_then(serde_json::Value::as_u64)
                            == Some(target.generation) =>
                {
                    result
                }
                _ => return Ok(None),
            }
        };
        let mut fired = false;
        let completed = read_attempt(&mut |attempt| {
            if result.disposition == UseDisposition::Committed {
                let charge = attempt
                    .load(&mut runtime, cannon, cause, self.owner_now().get())
                    .ok()?;
                fired = charge == Charge::Firing;
            }
            Some(())
        });
        // A settled receipt reports its durable spend even when the encounter moved on.
        if completed.is_none() && !recovered {
            return Err(());
        }
        if fired {
            self.states
                .chat
                .push_quest_feedback(command.game_session_id, EXCAVATION.discharge);
        }
        reject(result.disposition)
    }
}
