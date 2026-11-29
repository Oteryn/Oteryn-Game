//! Ordinary USE -> the shared consume/transform receipt -> existing condition and chat owners.
use super::ComposedFreshAdmission;
use super::connection::{UseCommand, UseOutcome};
use super::item_ref_admission::{NativeItemWeights, UseSourceHint};
use super::item_view::ItemKey;
use crate::durability::consume_transform::{ConsumeTransformRequest, ConsumeTransformResult};
use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::foundation::{CommandId, CommandRef, ExactActorRef};
use crate::gameplay_transport::actor_spell::NoveltyEffectRequest;
use oteryn_gameplay_items::novelty_items::{self, NoveltyEffects};
use oteryn_protocol_oteryn::world_object::{UseDisposition, UseIntent};
#[path = "novelty_ground_use.rs"]
mod ground;
#[path = "novelty_item_pending.rs"]
mod pending;

#[derive(Debug)]
pub(super) struct PendingItemEffect {
    pub actor: ExactActorRef,
    pub fence: CurrentCharacterItemFence,
    pub request: ConsumeTransformRequest,
    pub effects: NoveltyEffects,
    pub cue_position: crate::foundation::MovementLocalPosition,
    pub before_revision: u64,
    pub after: Option<crate::spell::cast::PlayerSpellState>,
    pub death: Option<super::actor_spell::PlayerDeath>,
}

fn is_watch(key: &str) -> bool {
    matches!(key, "oteryn:item.tibia.i2906" | "oteryn:item.tibia.i6091")
}

fn outcome(disposition: UseDisposition) -> UseOutcome {
    UseOutcome {
        disposition,
        ..UseOutcome::rejected()
    }
}

impl ComposedFreshAdmission<'_, '_, '_> {
    /// Outer None delegates a non-action item. Err keeps an ambiguous owner turn unsequenced.
    pub(super) async fn use_event_item_impl(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        intent: UseIntent,
        source: &UseSourceHint,
        visible_target: bool,
    ) -> Result<Option<UseOutcome>, ()> {
        if intent.use_with.is_none()
            && intent.use_with_map_item.is_none()
            && intent.use_with_position.is_none()
            && let Some(outcome) = self
                .use_shared_callback_handle(actor, command, source.key, None)
                .await
        {
            return Ok(Some(outcome));
        }
        if let Some(outcome) = self
            .use_map_harvest_handle(actor, command, &intent, source.key)
            .await?
        {
            return Ok(Some(outcome));
        }
        let Some(native) = self
            .active_generation
            .and_then(|active| active.native_gameplay())
        else {
            return Ok(None);
        };
        let Some(fence) = command.item_fence else {
            return Ok(None);
        };
        let command_ref = CommandRef::new(
            command.game_session_id,
            CommandId::new(command.command_id).map_err(|_| ())?,
        );
        let encoded = oteryn_protocol_oteryn::world_object::encode_item_use_intent(&intent)
            .map_err(|_| ())?;
        let pending_source = {
            let states = self.states.spell_states.lock().await;
            states
                .pending_item_effects
                .iter()
                .find(|memo| {
                    memo.actor == actor
                        && memo.request.command == command_ref
                        && memo.request.intent == encoded
                })
                .map(|memo| memo.request.source)
        };
        let retained = pending_source.map(|id| UseSourceHint::new(Some(ItemKey::Instance(id))));
        let source = retained.as_ref().unwrap_or(source);
        let id = pending_source
            .or(match source.key {
                Some(ItemKey::Instance(id)) => Some(id),
                _ => None,
            })
            .unwrap_or([0; 16]);
        let request = ConsumeTransformRequest {
            command: command_ref,
            source: id,
            target: None,
            intent: encoded,
        };
        let historical = match self
            .probe_plain_use_receipt(
                crate::durability::PlainUseReceipt::ConsumeTransform,
                command_ref,
            )
            .await
        {
            Ok(present) => present,
            Err(_) => {
                return Ok(Some(super::use_receipt_refused(
                    command,
                    "event_item_existence",
                )));
            }
        };
        if !historical && pending_source.is_none() {
            match source
                .candidate(self, command, "event_item_candidate", |definition| {
                    let key = &definition.production_key;
                    novelty_items::is_novelty(key)
                        || novelty_items::is_ground_action(key)
                        || is_watch(key)
                })
                .await
            {
                Ok(true) => {}
                Ok(false) => return Ok(None),
                Err(refusal) => return Ok(Some(refusal.into())),
            }
        }
        let Some(permit) = self.spell_lane_permit().await else {
            return Ok(Some(super::use_receipt_refused(
                command,
                "event_item_permit",
            )));
        };
        let content = NativeItemWeights(native).with_wheel(self.premium_coordinator);
        let replay = if historical || pending_source.is_some() {
            let budget = super::AdmissionRetryBudget::for_command(self.root);
            match budget
                .retry_command_guard(async || {
                    self.root
                        .consume_transform_detailed(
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
                })
                .await
            {
                Ok(Some(replay)) => Some(replay),
                Ok(None) if !historical => None,
                _ => {
                    return Ok(Some(super::use_receipt_refused(
                        command,
                        "event_item_replay",
                    )));
                }
            }
        } else {
            None
        };
        if let Some(receipt) = replay.as_ref() {
            if receipt.disposition == UseDisposition::Committed {
                if serde_json::from_value::<NoveltyEffects>(receipt.effects.clone()).is_ok() {
                    return self
                        .finish_novelty_item(actor, &request, replay.ok_or(())?)
                        .await
                        .map(Some);
                }
                return Ok(Some(outcome(receipt.disposition)));
            }
            // The original lottery route has its historical instance-tagged intent.
            // It must classify that receipt itself; all raw USE conflicts stay rejected.
            if receipt.recipe.as_deref() != Some("oteryn:lottery-ticket.v1") {
                return Ok(Some(outcome(receipt.disposition)));
            }
            return Ok(None);
        }
        match source
            .candidate(self, command, "event_ground_candidate", |definition| {
                novelty_items::is_ground_action(&definition.production_key)
            })
            .await
        {
            Ok(true) => {
                if let Some(outcome) = self
                    .use_ground_event_item(actor, command, &intent, &request, &permit)
                    .await?
                {
                    return Ok(Some(outcome));
                }
            }
            Ok(false) => {}
            Err(refusal) => return Ok(Some(refusal.into())),
        }
        match source
            .candidate(self, command, "event_carried_candidate", |definition| {
                novelty_items::is_novelty(&definition.production_key)
                    || is_watch(&definition.production_key)
            })
            .await
        {
            Ok(true) => {}
            Ok(false) => return Ok(None),
            Err(refusal) => return Ok(Some(refusal.into())),
        }
        let inventory = match self.read_use_inventory(fence).await {
            Ok(inventory) => inventory,
            Err(_) => {
                return Ok(Some(super::use_receipt_refused(
                    command,
                    "event_item_inventory",
                )));
            }
        };
        let carried = inventory
            .backpack
            .iter()
            .flat_map(|bag| bag.entries.iter().map(|entry| &entry.item))
            .chain(inventory.nested.iter().map(|(_, entry)| &entry.item))
            .chain(inventory.equipment.iter())
            .find(|item| item.item_instance_id == id);
        let Some(item) = carried else {
            return Ok(None);
        };
        // Crystal 201189f8 data/scripts/actions/tools/watch.lua:3-8 and
        // data/libs/functions/functions.lua:42-50. Watches read the same World
        // clock as the connection's CLOCK-1 projection; they never consume an item.
        if is_watch(&item.definition.production_key) {
            if intent.use_with.is_some()
                || intent.use_with_map_item.is_some()
                || intent.use_with_position.is_some()
            {
                return Ok(None);
            }
            let runtime = self.runtime.lock().await;
            if !runtime
                .player_control_facts(actor, command.game_session_id)
                .is_ok_and(|facts| facts.control_loss.is_none())
                || !runtime
                    .bound_attacker_lease(actor, command.game_session_id)
                    .is_ok_and(|lease| {
                        lease.character_id().as_bytes() == fence.character_id.as_bytes()
                            && lease.generation() == fence.character_lease_generation
                    })
                || runtime.binding().runtime_scope() != fence.runtime_scope
                || runtime.binding().scope_generation() != fence.scope_ownership_generation
            {
                return Ok(Some(outcome(UseDisposition::Rejected)));
            }
            let clock = crate::world_clock::WorldClockSource::new(
                crate::world_clock::DEFAULT_WORLD_CLOCK_EPOCH_UTC_MS,
            );
            let Some((now, minute)) =
                super::connection::FreshAdmissionAuthority::world_clock_utc_ms(self)
                    .and_then(|now| Some((now, clock.tibian_minute(now)?)))
            else {
                return Ok(Some(super::use_receipt_refused(command, "watch_clock")));
            };
            if cfg!(feature = "qualification-cast-evidence") {
                super::operator_event(&format!(
                    "event=qualification_watch_clock session={} command_id={} utc_ms={now}",
                    super::format_connection_trace(*command.game_session_id.as_bytes()),
                    command.command_id,
                ));
            }
            self.states.chat.push_quest_feedback(
                command.game_session_id,
                &format!("The time is {}:{:02}.", minute / 60, minute % 60),
            );
            return Ok(Some(outcome(UseDisposition::Committed)));
        }
        // Reward containers retain the existing craft receipt owner and its route.
        if !novelty_items::is_novelty(&item.definition.production_key) {
            return Ok(None);
        }
        let plan = novelty_items::plan(
            native,
            &item.definition,
            *command.game_session_id.as_bytes(),
            command.command_id,
            id,
        );
        let Some(plan) = plan else {
            return Ok(Some(outcome(UseDisposition::NotPossible)));
        };
        let effects: NoveltyEffects = serde_json::from_value(plan.effects).map_err(|_| ())?;
        if !self
            .states
            .player_trades
            .physical(command.game_session_id, Some(id))
        {
            return Ok(Some(outcome(UseDisposition::Rejected)));
        }
        {
            let runtime = self.runtime.lock().await;
            let mut states = self.states.spell_states.lock().await;
            let target = if effects.require_player_target {
                let Some(wanted) = intent.use_with else {
                    return Ok(Some(outcome(UseDisposition::NoTarget)));
                };
                let visible = runtime.visible_entities();
                let Some(target) = visible.players.iter().find(|entry| {
                    entry.actor.placement_identity() == wanted.identity
                        && entry.generation == wanted.generation
                }) else {
                    return Ok(Some(outcome(UseDisposition::TargetIllegal)));
                };
                if !visible_target && target.actor != actor {
                    return Ok(Some(outcome(UseDisposition::TargetIllegal)));
                }
                let at = runtime
                    .read_actor_position(actor)
                    .map_err(|_| ())?
                    .position();
                // Crystal actions.cpp default Action reach.
                if !oteryn_gameplay_items::reach::within_reach(
                    (at.x, at.y, i32::from(at.floor)),
                    (
                        target.position.x,
                        target.position.y,
                        i32::from(target.position.floor),
                    ),
                ) {
                    return Ok(Some(outcome(UseDisposition::TooFar)));
                }
                Some(target.actor)
            } else {
                None
            };
            if let Err(disposition) = states.prepare_novelty_effect(
                &runtime,
                native,
                NoveltyEffectRequest {
                    actor,
                    fence,
                    request: &request,
                    effects,
                    target,
                    now_us: self.owner_now().get(),
                },
            ) {
                return Ok(Some(outcome(disposition)));
            }
        }
        let receipt = self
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
            .map_err(|_| ())?
            .ok_or(())?;
        self.finish_novelty_item(actor, &request, receipt)
            .await
            .map(Some)
    }

    pub(in crate::gameplay_transport) async fn finish_novelty_item(
        &self,
        actor: ExactActorRef,
        request: &ConsumeTransformRequest,
        receipt: ConsumeTransformResult,
    ) -> Result<UseOutcome, ()> {
        let runtime = self.runtime.lock().await;
        let mut states = self.states.spell_states.lock().await;
        if let Some((effects, position)) =
            states.settle_novelty_effect(&runtime, actor, request, &receipt)?
        {
            states.publish_novelty_visuals(&runtime, actor, position, &effects);
            self.states.chat.publish_item_speech(
                &runtime,
                actor,
                request.command.game_session_id(),
                &effects,
            );
        }
        Ok(outcome(receipt.disposition))
    }
}
