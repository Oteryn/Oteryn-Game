//! Source-bound cannon use and recurring vulnerability in the excavation room.

use crate::durability::consume_transform::{ConsumeTransformFences, ConsumeTransformRequest};
use crate::foundation::{ChannelRuntimeV1, CommandId, CommandRef, ExactActorRef};
use crate::gameplay_transport::host::{QuestHost, QuestOwner};
use oteryn_gameplay_dispatch_core::gameplay_transport::connection::{UseCommand, UseOutcome};
use oteryn_gameplay_dispatch_core::gameplay_transport::encounter_phases::{PaidEffect, PaidUse};
use oteryn_gameplay_dispatch_core::gameplay_transport::item_ref_admission::NativeItemWeights;
use oteryn_gameplay_dispatch_core::gameplay_transport::item_view::ItemKey;
use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::encounter::cannon_window::Charge;
use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::encounter::mimar::{
    Attempt, EXCAVATION,
};
use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::matches;
use oteryn_gameplay_quests::quest::make_believe;
use oteryn_protocol_oteryn::world_object::{
    UseDisposition, UseIntent, UseTarget, encode_item_use_intent,
};

/// What became of a taken Crystal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Load {
    Done,
    /// The cannon stands but takes no load now.
    Refused,
    /// The fight ended, so nothing is left to load.
    Gone,
}

impl<H: QuestHost> QuestOwner<'_, '_, '_, '_, H> {
    #[allow(clippy::result_unit_err)]
    pub async fn use_mimar_crystal(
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
        // A load whose answer got lost keeps its place in the cannon, so it comes first.
        self.settle_lost_uses().await;
        let Some(permit) = self.host.optional_spell_lane_permit().await else {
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
        // interleaves. A lost outcome stays an open paid use: its retry or the
        // Channel's own pass settles the load from the durable receipt.
        let recovered = wanted.is_none();
        let mut writer = None;
        let result = if let Some(source) = wanted {
            let waiting = {
                let states = self.states.spell_states.lock().await;
                states
                    .encounter_phases
                    .paid_uses
                    .cannon_loads(cannon, cause)
            };
            if !self
                .states
                .player_trades
                .physical(command.game_session_id, Some(source))
                || read_attempt(&mut |attempt| {
                    attempt.tick(&mut runtime, self.owner_now().get());
                    (!attempt.closing
                        && attempt.battery.can_load(cannon, waiting)
                        && runtime.contains_live_creature(attempt.boss))
                    .then_some(())
                })
                .is_none()
            {
                return reject(UseDisposition::Rejected);
            }
            writer = {
                let states = self.states.spell_states.lock().await;
                let uses = &states.encounter_phases.paid_uses;
                uses.open(cause, &wire, item_fence, PaidEffect::Cannon(cannon))
            };
            let Some(repeated) = writer.as_ref().map(|writer| writer.repeated) else {
                return reject(UseDisposition::Rejected);
            };
            let weights = NativeItemWeights(native).for_admission(&self.0);
            let write = self.root.charge_mimar_cannon(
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
                &weights,
            );
            #[cfg(any(test, feature = "test-support"))]
            let write =
                oteryn_gameplay_dispatch_core::gameplay_transport::command_write::test_use_writer(
                    write,
                );
            match write.await {
                Ok(Some(result)) if result.disposition == UseDisposition::Committed => result,
                Ok(result) => {
                    // An earlier attempt of this command may still have taken the Crystal.
                    if !repeated {
                        self.close_paid_use(cause).await;
                    }
                    return reject(
                        result.map_or(UseDisposition::Rejected, |result| result.disposition),
                    );
                }
                // Only a pass that never started proves that the Crystal is still there.
                Err(error) => {
                    if error.is_holder_unavailable() && !repeated {
                        self.close_paid_use(cause).await;
                    }
                    return Err(());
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
        let loaded = self.load_cannon(&mut runtime, cannon, cause);
        if loaded != Load::Refused {
            self.close_paid_use(cause).await;
        }
        drop(writer);
        // A settled receipt reports its durable spend even when the encounter moved on.
        if loaded != Load::Done && !recovered {
            return Err(());
        }
        reject(result.disposition)
    }

    /// Load the cannon with a taken Crystal, once per command.
    pub fn load_cannon(
        &self,
        runtime: &mut ChannelRuntimeV1,
        cannon: ExactActorRef,
        command: CommandRef,
    ) -> Load {
        let charge = {
            let Ok(mut visits) = self.states.quest_callbacks.encounters.lock() else {
                return Load::Gone;
            };
            let Some(attempt) = visits
                .returns
                .iter_mut()
                .filter_map(|pending| pending.visit.mimar.as_mut())
                .find(|attempt| attempt.battery.cannons().contains(&cannon))
            else {
                return Load::Gone;
            };
            if attempt.battery.has_loaded(command) {
                return Load::Done;
            }
            attempt.load(runtime, cannon, command, self.owner_now().get())
        };
        if matches!(charge, Ok(Charge::Firing)) {
            self.states
                .chat
                .push_quest_feedback(command.game_session_id(), EXCAVATION.discharge);
        }
        match charge {
            Ok(_) => Load::Done,
            Err(_) if runtime.contains_live_creature(cannon) => Load::Refused,
            Err(_) => Load::Gone,
        }
    }

    pub async fn close_paid_use(&self, command: CommandRef) {
        let states = self.states.spell_states.lock().await;
        states.encounter_phases.paid_uses.close(command);
    }

    /// Settle a load whose durable answer got lost: a taken Crystal still charges the cannon,
    /// also after its player left the fight. While the cannon stands but takes nothing (the
    /// battery just fired), the load waits for the next pass.
    pub async fn settle_lost_load(&self, lost: &PaidUse, cannon: ExactActorRef, taken: bool) {
        let mut runtime = self.runtime.lock().await;
        let states = self.states.spell_states.lock().await;
        let uses = &states.encounter_phases.paid_uses;
        if taken && self.load_cannon(&mut runtime, cannon, lost.command) == Load::Refused {
            uses.defer(lost.command);
            return;
        }
        if taken || uses.is_lost(lost) {
            uses.close(lost.command);
        }
    }
}
