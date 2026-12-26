//! Ordinary USE -> the shared consume/transform receipt -> existing condition and chat owners.
use super::connection::{UseCommand, UseOutcome};
use super::item_ref_admission::NativeItemWeights;
use super::item_view::ItemKey;
use super::{ComposedFreshAdmission, bundle_map_position, depot};
use crate::durability::consume_transform::{
    ConsumeTransformFences, ConsumeTransformRequest, ConsumeTransformResult,
};
use crate::durability::item_mint::TypedDefinitionRef;
use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::foundation::{CommandId, CommandRef, ExactActorRef, MovementLocalPosition};
use crate::gameplay_transport::actor_spell::NoveltyEffectRequest;
use oteryn_gameplay_items::novelty_items::{
    self, GHOSTSILVER_LANTERN_UNLIT, NoveltyEffects, NoveltyKind,
};
use oteryn_protocol_oteryn::world_object::{UseDisposition, UseIntent, UseTarget};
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
    pub lantern_clue: Option<&'static str>,
    pub cue_position: crate::foundation::MovementLocalPosition,
    pub before_revision: u64,
    pub after: Option<crate::spell::cast::PlayerSpellState>,
    pub death: Option<super::actor_spell::PlayerDeath>,
}

#[cfg(test)]
tokio::task_local! {
    pub(super) static NOVELTY_PROBE_COMMIT_LOSS: std::sync::Arc<std::sync::atomic::AtomicBool>;
    pub(super) static BEFORE_NOVELTY_WRITE: std::cell::Cell<Option<super::logout::RetryBarrier>>;
}

pub(super) fn is_watch(key: &str) -> bool {
    key.strip_prefix("oteryn:item.tibia.i")
        .and_then(|id| id.parse().ok())
        .is_some_and(is_watch_id)
}

pub(super) fn is_watch_id(id: u16) -> bool {
    (NOVELTY_SOURCES.range.0..=NOVELTY_SOURCES.range.1).contains(&id)
        || NOVELTY_SOURCES.watches.contains(&id)
}

fn outcome(disposition: UseDisposition) -> UseOutcome {
    UseOutcome {
        disposition,
        ..UseOutcome::rejected()
    }
}

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) fn publish_watch_time(&self, command: UseCommand) -> Result<(), ()> {
        let now = super::connection::FreshAdmissionAuthority::world_clock_utc_ms(self).ok_or(())?;
        let minute = crate::world_clock::WorldClockSource::new(
            crate::world_clock::DEFAULT_WORLD_CLOCK_EPOCH_UTC_MS,
        )
        .tibian_minute(now)
        .ok_or(())?;
        self.states.chat.push_quest_feedback(
            command.game_session_id,
            &format!("The time is {}:{:02}.", minute / 60, minute % 60),
        );
        Ok(())
    }

    pub(super) fn use_channel_watch(
        &self,
        runtime: &crate::foundation::ChannelRuntimeV1,
        actor: ExactActorRef,
        command: UseCommand,
        fence: CurrentCharacterItemFence,
        intent: &UseIntent,
    ) -> Result<Option<UseOutcome>, ()> {
        if intent.use_with.is_some()
            || intent.use_with_map_item.is_some()
            || intent.use_with_position.is_some()
        {
            return Ok(None);
        }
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
        self.publish_watch_time(command)?;
        Ok(Some(outcome(UseDisposition::Committed)))
    }

    /// Outer None delegates a non-action item. Err keeps an ambiguous owner turn unsequenced.
    pub(super) async fn use_event_item_impl(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        intent: UseIntent,
        source: Option<ItemKey>,
        visible_target: bool,
    ) -> Result<Option<UseOutcome>, ()> {
        if let Some(outcome) = self
            .use_torch_intent(actor, command, &intent, source)
            .await?
        {
            return Ok(Some(outcome));
        }
        if intent.use_with_map_item.is_none()
            && let Some(outcome) = self
                .use_carried_demand(actor, command, &intent, source, None)
                .await?
        {
            return Ok(Some(outcome));
        }
        if intent.use_with.is_none()
            && intent.use_with_map_item.is_none()
            && intent.use_with_position.is_none()
            && let Some(outcome) = self
                .use_shared_callback_handle(actor, command, source, None, None)
                .await
        {
            return Ok(Some(outcome));
        }
        if let Some(outcome) = self
            .use_map_harvest_handle(actor, command, &intent, source)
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
        let definition = if let UseTarget::ItemByDefinition(wanted) = intent.target {
            if intent.use_with.is_some()
                || intent.use_with_map_item.is_some()
                || intent.use_with_position.is_some()
            {
                return Ok(None);
            }
            let runtime = self.runtime.lock().await;
            let Some((key, revision)) =
                super::item_ref_admission::pinned_index(&runtime, self.active_generation)
                    .and_then(|index| index.definition_at(wanted))
            else {
                return Ok(None);
            };
            if !is_watch(key)
                && novelty_items::rule_for_key(key)
                    .is_none_or(|rule| rule.kind != NoveltyKind::CarriedTransform)
            {
                return Ok(None);
            }
            Some(TypedDefinitionRef {
                family: "Item".into(),
                production_key: key.into(),
                revision_ref: revision.into(),
            })
        } else {
            None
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
        let id = pending_source
            .or(match source {
                Some(ItemKey::Instance(id)) => Some(id),
                _ => None,
            })
            .unwrap_or([0; 16]);
        let mut request = ConsumeTransformRequest {
            command: command_ref,
            source: id,
            target: None,
            intent: encoded,
        };
        if definition.is_none()
            && pending_source.is_none()
            && super::use_admission::rules_out(command, source, |definition| {
                let key = &definition.production_key;
                key == crate::durability::consume_transform::CRYSTAL_PACKAGE
                    || is_watch(key)
                    || novelty_items::rule_for_key(key).is_some()
            })
        {
            return Ok(None);
        }
        let permit = self.optional_spell_lane_permit().await.ok_or(())?;
        let content = NativeItemWeights(native).for_admission(self);
        // The original bounded USE bytes identify history even when both item and view handle
        // have retired. No current inventory or target read may precede this probe.
        let replay = self.root.consume_transform_detailed(
            &permit,
            self.character,
            self.holder,
            fence,
            request.clone(),
            native,
            &content,
            true,
        );
        #[cfg(test)]
        let replay = async {
            if let Ok(armed) = NOVELTY_PROBE_COMMIT_LOSS.try_with(Clone::clone) {
                crate::durability::with_commit_transport_loss(armed, replay).await
            } else {
                replay.await
            }
        };
        let replay = replay.await;
        let replay = match replay {
            Ok(replay) => replay,
            Err(_) if pending_source.is_some() => return Err(()),
            Err(error) => {
                self.mark_use_receipt(command, None);
                // A busy holder parks the command until its turn instead of refusing it.
                super::command_write::record_prewrite_read_error(&error);
                return Ok(Some(outcome(UseDisposition::Rejected)));
            }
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
        if definition.is_none()
            && !super::use_admission::is_fresh_and_carried(command, request.source)
            && let Some(outcome) = self
                .use_ground_event_item(actor, command, &intent, &request, &permit)
                .await?
        {
            return Ok(Some(outcome));
        }
        let mut lane = Some(permit);
        let inventory = match self
            .read_use_inventory(fence, async |retake| {
                if retake {
                    lane = self.optional_spell_lane_permit().await;
                    lane.is_some()
                } else {
                    lane = None;
                    true
                }
            })
            .await
        {
            Ok(inventory) => inventory,
            Err(crate::durability::item_use::ItemUseError::Unavailable(error))
                if error.is_holder_unavailable() =>
            {
                super::command_write::record_prewrite_read_error(&error);
                return Ok(Some(outcome(UseDisposition::Rejected)));
            }
            Err(_) => {
                super::command_write::record_read_failed();
                return Err(());
            }
        };
        let permit = lane.ok_or(())?;
        if let Some(definition) = definition {
            let states = self.states.spell_states.lock().await;
            let reserved = states
                .item_uses
                .reserved_sources(actor, command.game_session_id);
            request.source = match inventory.first_novelty_source(&definition, reserved) {
                Ok(id) => id,
                Err(oteryn_gameplay_items::hotkey_search::HotkeyRefusal::BoundExceeded) => {
                    return Ok(Some(outcome(UseDisposition::Rejected)));
                }
                Err(_) => return Ok(Some(outcome(UseDisposition::NothingToUse))),
            };
        }
        let id = request.source;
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
        if item.definition.production_key == crate::durability::consume_transform::CRYSTAL_PACKAGE {
            if intent.use_with.is_some()
                || intent.use_with_map_item.is_some()
                || intent.use_with_position.is_some()
                || !self
                    .states
                    .player_trades
                    .physical(command.game_session_id, Some(id))
            {
                return Ok(Some(outcome(UseDisposition::Rejected)));
            }
            {
                let runtime = self.runtime.lock().await;
                let states = self.states.spell_states.lock().await;
                if states.is_dead(actor)
                    || !states.spell_idle(&runtime, actor, command.game_session_id)
                {
                    return Ok(Some(outcome(UseDisposition::Rejected)));
                }
            }
            self.mark_use_receipt(
                command,
                Some(super::session_ingress::UseReceipt::CrystalPackage),
            );
            let write = self.root.unpack_crystal(
                ConsumeTransformFences {
                    permit: &permit,
                    recovery: self.character,
                    node: self.holder,
                    item: fence,
                },
                request,
                native,
                &content,
                false,
            );
            let receipt = self.crystal_write_result(command, write).await?.ok_or(())?;
            self.record_crystal_outcome(command, receipt.disposition);
            return Ok(Some(outcome(receipt.disposition)));
        }
        // Crystal 201189f8 data/scripts/actions/tools/watch.lua:3-8 and
        // data/libs/functions/functions.lua:42-50. Watches read the same World
        // clock as the connection's CLOCK-1 projection; they never consume an item.
        if is_watch(&item.definition.production_key) {
            let runtime = self.runtime.lock().await;
            return self.use_channel_watch(&runtime, actor, command, fence, &intent);
        }
        // Reward containers retain the existing craft receipt owner and its route.
        let Some(rule) = novelty_items::rule_for_key(&item.definition.production_key) else {
            return Ok(None);
        };
        if rule.carried_disguise()
            && (intent.use_with.is_some()
                || intent.use_with_map_item.is_some()
                || intent.use_with_position.is_some())
        {
            return Ok(Some(outcome(UseDisposition::Rejected)));
        }
        if rule.kind == NoveltyKind::Dice {
            let mut runtime = self.runtime.lock().await;
            if bundle_map_position(&mut runtime, self.movement_cells(), actor)
                .is_some_and(|at| depot::locker_within(at.map, at.at, 1).is_some())
            {
                return Ok(Some(outcome(UseDisposition::NotPossible)));
            }
        }
        let plan = novelty_items::plan(
            native,
            &item.definition,
            *command.game_session_id.as_bytes(),
            command.command_id,
            id,
        );
        let Some(plan) = plan else {
            if novelty_items::is_special_firework(&item.definition.production_key) {
                self.states
                    .chat
                    .push_quest_feedback(command.game_session_id, novelty_items::IN_A_CONTAINER);
            }
            return Ok(Some(outcome(UseDisposition::NotPossible)));
        };
        let effects: NoveltyEffects = serde_json::from_value(plan.effects).map_err(|_| ())?;
        if effects.kind == NoveltyKind::CarriedTransform
            && (intent.use_with.is_some()
                || intent.use_with_map_item.is_some()
                || intent.use_with_position.is_some())
        {
            return Ok(None);
        }
        if !self
            .states
            .player_trades
            .physical(command.game_session_id, Some(id))
        {
            return Ok(Some(outcome(UseDisposition::Rejected)));
        }
        {
            let (runtime, mut states) =
                super::lock_runtime_and_spell_states(&self.runtime, &self.states.spell_states)
                    .await;
            let target = if effects.require_player_target {
                let Some(wanted) = intent.use_with else {
                    return Ok(Some(outcome(UseDisposition::NoTarget)));
                };
                let visible = runtime.visible_players_and_npcs();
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
                    lantern_key: effects.source_item_id == GHOSTSILVER_LANTERN_UNLIT
                        && carries_lantern_key(&inventory),
                    effects,
                    target,
                    now_us: self.owner_now().get(),
                },
            ) {
                return Ok(Some(outcome(disposition)));
            }
        }
        #[cfg(test)]
        if let Ok(Some(barrier)) = BEFORE_NOVELTY_WRITE.try_with(std::cell::Cell::take) {
            barrier.0.notify_one();
            barrier.1.notified().await;
        }
        // The reads above return the holder in the background, so another owner can have it
        // now. A refused checkout has issued nothing: wait for the turn, do not end the session.
        let receipt = match super::AdmissionRetryBudget::for_command(self.root)
            .retry_durability("event_item_use", || {
                self.root.consume_transform_detailed(
                    &permit,
                    self.character,
                    self.holder,
                    fence,
                    request.clone(),
                    native,
                    &content,
                    false,
                )
            })
            .await
        {
            Ok(receipt) => receipt.ok_or(())?,
            // The connection owner waits for the turn itself and then runs the whole USE again.
            Err(error) if error.is_holder_unavailable() => {
                self.states
                    .spell_states
                    .lock()
                    .await
                    .release_novelty_effect(actor, &request);
                super::command_write::record_prewrite_read_error(&error);
                return Ok(Some(outcome(UseDisposition::Rejected)));
            }
            Err(_) => return Err(()),
        };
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
        if receipt.disposition != UseDisposition::Committed
            && let Some(text) = receipt
                .effects
                .get("refusal")
                .and_then(serde_json::Value::as_str)
        {
            self.states
                .chat
                .push_quest_feedback(request.command.game_session_id(), text);
        }
        let (runtime, mut states) =
            super::lock_runtime_and_spell_states(&self.runtime, &self.states.spell_states).await;
        let clue = states.pending_item_effects.iter().find_map(|memo| {
            (memo.actor == actor && memo.request.command == request.command)
                .then_some(memo.lantern_clue)
                .flatten()
        });
        if let Some((effects, position)) =
            states.settle_novelty_effect(&runtime, actor, request, &receipt)?
        {
            states.publish_novelty_visuals(&runtime, actor, position, &effects);
            self.light_firework(&effects);
            self.states.chat.publish_item_speech(
                &runtime,
                actor,
                request.command.game_session_id(),
                &effects,
            );
            if let Some(notice) = effects
                .personal
                .as_ref()
                .and_then(|personal| personal.notice.as_deref())
            {
                self.states
                    .chat
                    .push_quest_feedback(request.command.game_session_id(), notice);
            }
            if let Some(clue) = clue {
                self.states
                    .chat
                    .push_quest_feedback(request.command.game_session_id(), clue);
            }
        }
        Ok(outcome(receipt.disposition))
    }
}

pub(super) fn carries_lantern_key(
    inventory: &crate::durability::item_use::ItemUseInventory,
) -> bool {
    inventory
        .equipment
        .iter()
        .chain(
            inventory
                .backpack
                .iter()
                .flat_map(|bag| bag.entries.iter().map(|entry| &entry.item)),
        )
        .chain(inventory.nested.iter().map(|(_, entry)| &entry.item))
        .any(|item| item.definition.production_key == NOVELTY_SOURCES.key)
}

pub(super) fn lantern_feedback(at: MovementLocalPosition, has_key: bool) -> &'static str {
    if at.floor.abs_diff(NOVELTY_SOURCES.floor) >= 2
        || at.x.abs_diff(NOVELTY_SOURCES.x) >= 2
        || at.y.abs_diff(NOVELTY_SOURCES.y) >= 2
    {
        NOVELTY_SOURCES.glow
    } else if has_key {
        NOVELTY_SOURCES.unlocked
    } else {
        NOVELTY_SOURCES.locked
    }
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct NoveltySources<'a> {
    pub(super) lantern: &'a str,
    range: (u16, u16),
    watches: [u16; 3],
    key: &'a str,
    glow: &'a str,
    unlocked: &'a str,
    locked: &'a str,
    x: i32,
    y: i32,
    floor: i16,
}

// Invalid embedded content is a build defect.
#[allow(clippy::expect_used)]
pub(super) static NOVELTY_SOURCES: std::sync::LazyLock<NoveltySources<'static>> =
    std::sync::LazyLock::new(|| {
        serde_json::from_str(include_str!(
            "../../../../../content/items/watches-and-lantern.json"
        ))
        .expect("invalid watches-and-lantern content")
    });

#[test]
fn loads_novelty_sources() {
    assert!(NOVELTY_SOURCES.range.0 <= NOVELTY_SOURCES.range.1);
}
