//! USE cosmetic items through the shared item-action transaction and existing Premium owner.

use crate::durability::consume_transform::{ConsumeTransformRequest, GroundActionContext};
use crate::durability::item_mint::TypedDefinitionRef;
use crate::foundation::{CommandId, CommandRef, ExactActorRef};
use crate::gameplay_transport::host::{ItemsHost, ItemsOwner};
use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::novelty_item_owner::NoveltyEffectRequest;
use oteryn_gameplay_dispatch_core::gameplay_transport::connection::{UseCommand, UseOutcome};
use oteryn_gameplay_dispatch_core::gameplay_transport::item_ref_admission::NativeItemWeights;
use oteryn_gameplay_dispatch_core::gameplay_transport::item_view::ItemKey;
use oteryn_gameplay_dispatch_core::gameplay_transport::spell_premium_coordinator::RegisteredSpellAccessOwner;
use oteryn_gameplay_items::novelty_items::{NoveltyEffects, NoveltyKind};
use oteryn_protocol_oteryn::world_object::{UseDisposition, UseIntent, UseTarget};

pub use oteryn_gameplay_dispatch_core::gameplay_transport::cosmetic_item_use::{
    CARRIED, CarriedItemUse, QuestItemCommand, TOOLS, ToolBindings,
};

mod outfit_feedback;

impl<H: ItemsHost> ItemsOwner<'_, '_, '_, '_, H> {
    #[allow(clippy::result_unit_err)]
    pub async fn use_cosmetic_item_impl(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        intent: UseIntent,
        source: Option<ItemKey>,
    ) -> Result<Option<UseOutcome>, ()> {
        // Named-House actions belong to the existing House item owner. In particular,
        // do not run a Channel-only receipt probe before that owner can see the command.
        if matches!(
            command.item_fence.map(|fence| fence.runtime_scope),
            Some(crate::foundation::RuntimeScopeRefV1::Instance { .. })
        ) {
            return Ok(None);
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
        if oteryn_gameplay_dispatch_core::gameplay_transport::use_admission::rules_out(
            command,
            source,
            |definition| {
                oteryn_gameplay_items::item_cosmetics::rule(&definition.production_key).is_some()
            },
        ) {
            return Ok(None);
        }
        // A hotkey names the kind only; the carried item is chosen from the inventory below.
        let wanted = if let UseTarget::ItemByDefinition(wanted) = intent.target {
            let runtime = self.runtime.lock().await;
            let Some((key, revision)) =
                oteryn_gameplay_dispatch_core::gameplay_transport::item_ref_admission::pinned_index(
                    &runtime,
                    self.active_generation,
                )
                .and_then(|index| index.definition_at(wanted))
            else {
                return Ok(None);
            };
            if oteryn_gameplay_items::item_cosmetics::rule(key).is_none() {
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
                        && memo.effects.kind == NoveltyKind::Cosmetic
                })
                .map(|memo| memo.request.source)
        };
        let mut source = pending_source
            .or(match source {
                Some(ItemKey::Instance(id)) => Some(id),
                _ => None,
            })
            .unwrap_or([0; 16]);
        let mut request = ConsumeTransformRequest {
            command: command_ref,
            source,
            target: None,
            intent: encoded,
        };
        let outcome = |disposition| UseOutcome {
            disposition,
            ..UseOutcome::rejected()
        };
        let content = NativeItemWeights(native).with_suspended_imbuements(&self.0, None);
        // The probe only reads a past receipt. Repeat an interrupted read before any
        // consumption or unlock is prepared; a failure here has issued nothing. Each
        // attempt takes the lane again, so nobody waits for it behind a busy holder.
        let (permit, replay) = oteryn_gameplay_dispatch_core::gameplay_transport::AdmissionRetryBudget::for_command(self.root)
            .retry_durability("cosmetic_use_receipt", || async {
                let permit = self
                    .host.optional_spell_lane_permit()
                    .await
                    .ok_or(crate::durability::DurabilityError::Unavailable)?;
                let replay = self
                    .root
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
                    .map_err(oteryn_gameplay_dispatch_core::gameplay_transport::command_write::repeat_cancelled_read)?;
                Ok((permit, replay))
            })
            .await
            .map_err(|_| oteryn_gameplay_dispatch_core::gameplay_transport::command_write::record_read_failed())?;
        if let Some(receipt) = replay.as_ref()
            && receipt.effects.get("cosmetic").is_some()
        {
            return self
                .finish_cosmetic_item(actor, &request, replay.ok_or(())?)
                .await
                .map(Some);
        }
        let inventory = self.use_inventory(fence).await.map_err(|_| ())?;
        if let Some(wanted) = wanted.as_ref()
            && pending_source.is_none()
        {
            let states = self.states.spell_states.lock().await;
            let reserved = states
                .item_uses
                .reserved_sources(actor, command.game_session_id);
            source = match inventory.first_novelty_source(wanted, reserved) {
                Ok(id) => id,
                Err(oteryn_gameplay_items::hotkey_search::HotkeyRefusal::BoundExceeded) => {
                    return Ok(Some(outcome(UseDisposition::Rejected)));
                }
                Err(_) => return Ok(Some(outcome(UseDisposition::NothingToUse))),
            };
            request.source = source;
        }
        let item = inventory
            .backpack
            .iter()
            .flat_map(|bag| bag.entries.iter().map(|entry| &entry.item))
            .chain(inventory.nested.iter().map(|(_, entry)| &entry.item))
            .find(|item| item.item_instance_id == source);
        let (definition, ground_source) = if let Some(item) = item {
            (item.definition.clone(), None)
        } else {
            let Some(ground) = self
                .root
                .read_ground_action_source(self.character, fence, source)
                .await
                .map_err(oteryn_gameplay_dispatch_core::gameplay_transport::flag_checkout)?
            else {
                return Ok(None);
            };
            (ground.definition().clone(), Some(ground))
        };
        let Some(rule) = oteryn_gameplay_items::item_cosmetics::rule(&definition.production_key)
        else {
            return Ok(None);
        };
        // OT-only captures remain refused unless this active catalogue explicitly
        // promotes the exact source item, donor and complete native rule bytes.
        let source_allowed = oteryn_gameplay_items::item_cosmetics::source_policy_allows(
            rule,
            native.cosmetics(),
            &definition.production_key,
        );
        if !source_allowed
            && matches!(
                rule.mode,
                oteryn_gameplay_items::item_cosmetics::Mode::RandomOutfit
                    | oteryn_gameplay_items::item_cosmetics::Mode::RandomMount
            )
        {
            return Ok(Some(outcome(UseDisposition::NotPossible)));
        }
        if let Some(receipt) = replay {
            return Ok(Some(outcome(receipt.disposition)));
        }
        if !source_allowed {
            return Ok(Some(outcome(UseDisposition::NotPossible)));
        }
        if intent.use_with.is_some()
            || intent.use_with_map_item.is_some()
            || intent.use_with_position.is_some()
        {
            return Ok(Some(outcome(UseDisposition::NothingToUse)));
        }
        // Afflicted chooses its remaining inputs internally. The existing service
        // exclusion closes/refuses an active offer before resolving those pieces.
        let trade_allows = if rule.mode == oteryn_gameplay_items::item_cosmetics::Mode::Pieces {
            self.states
                .player_trades
                .physical_service(command.game_session_id)
        } else {
            self.states
                .player_trades
                .physical(command.game_session_id, Some(source))
        };
        if !trade_allows {
            return Ok(Some(outcome(UseDisposition::Rejected)));
        }
        {
            let (runtime, states) =
                oteryn_gameplay_dispatch_core::gameplay_transport::lock_runtime_and_spell_states(
                    &self.runtime,
                    &self.states.spell_states,
                )
                .await;
            if states.is_dead(actor) || !states.spell_idle(&runtime, actor, command.game_session_id)
            {
                return Ok(Some(outcome(UseDisposition::Rejected)));
            }
        }
        let ground = if let Some(source) = ground_source {
            let Some(room) = self.rooms().gate_ground_item_action() else {
                return Ok(Some(outcome(UseDisposition::NotPossible)));
            };
            let runtime = self.runtime.lock().await;
            match GroundActionContext::from_native_owner(
                room,
                &runtime,
                actor,
                command.game_session_id,
                source,
            ) {
                Ok(context) => Some(context),
                Err(_) => return Ok(Some(outcome(UseDisposition::TargetIllegal))),
            }
        } else {
            None
        };
        // The registered session selects the existing account Premium owner. Cosmetic
        // acquisition does not depend on a spell build or promotion. The durable helper
        // independently matches this view to the fenced Character's account and rechecks
        // its trusted clock after waiting for transaction locks.
        let premium = match (
            self.premium_coordinator,
            self.host.session_account(command.game_session_id),
        ) {
            (Some(coordinator), Some(account)) => {
                let _ = coordinator.premium_gate(account).await;
                coordinator.view(account)
            }
            _ => std::sync::Arc::new(RegisteredSpellAccessOwner::unavailable()),
        };
        if native.cosmetics().is_some() {
            let choice = oteryn_gameplay_items::item_cosmetics::select_for_command(
                rule,
                *command.game_session_id.as_bytes(),
                command.command_id,
                source,
            )
            .ok_or(())?;
            let effects = NoveltyEffects {
                kind: NoveltyKind::Cosmetic,
                source_item_id: rule.item_id,
                donor: rule.donor.clone(),
                cues: choice.cues.clone(),
                speech: choice.speech.clone(),
                private_speech: choice.private_speech,
                require_head: false,
                require_player_target: false,
                dice_value: None,
                costume: None,
                damage: None,
                achievement: None,
                achievement_progress: Vec::new(),
                timed_output: None,
                blessing: None,
                personal: None,
                ground: None,
            };
            let (runtime, mut states) =
                oteryn_gameplay_dispatch_core::gameplay_transport::lock_runtime_and_spell_states(
                    &self.runtime,
                    &self.states.spell_states,
                )
                .await;
            if let Err(disposition) = states.prepare_novelty_effect(
                &runtime,
                native,
                NoveltyEffectRequest {
                    actor,
                    fence,
                    request: &request,
                    lantern_key: false,
                    effects,
                    target: None,
                    now_us: self.owner_now().get(),
                },
            ) {
                return Ok(Some(outcome(disposition)));
            }
        }
        // Source cosmetic effects remain on the player even when the acquisition
        // item lies on Ground; only its custody proof changes.
        if (CARRIED.recover[0]..=CARRIED.recover[1]).contains(&u64::from(rule.item_id)) {
            self.host.schedule_quest_refresh(command.game_session_id);
        }
        let receipt = if let Some(ground) = ground.as_ref() {
            self.root
                .consume_transform_on_ground_with_cosmetic_premium(
                    &permit,
                    self.character,
                    self.holder,
                    fence,
                    request.clone(),
                    native,
                    &content,
                    ground,
                    Some(premium.as_ref()),
                )
                .await
        } else {
            self.root
                .consume_transform_with_cosmetic_premium(
                    &permit,
                    self.character,
                    self.holder,
                    fence,
                    request.clone(),
                    native,
                    &content,
                    false,
                    Some(premium.as_ref()),
                )
                .await
        }
        .map_err(oteryn_gameplay_dispatch_core::gameplay_transport::flag_checkout)?
        .ok_or(())?;
        self.finish_cosmetic_item(actor, &request, receipt)
            .await
            .map(Some)
    }

    #[allow(clippy::result_unit_err)]
    pub async fn finish_cosmetic_item(
        &self,
        actor: ExactActorRef,
        request: &ConsumeTransformRequest,
        receipt: crate::durability::consume_transform::ConsumeTransformResult,
    ) -> Result<UseOutcome, ()> {
        let (runtime, mut states) =
            oteryn_gameplay_dispatch_core::gameplay_transport::lock_runtime_and_spell_states(
                &self.runtime,
                &self.states.spell_states,
            )
            .await;
        let original_pending = states.pending_item_effects.iter().any(|memo| {
            memo.actor == actor
                && memo.request.command == request.command
                && memo.request.source == request.source
                && memo.request.target == request.target
                && memo.request.intent == request.intent
        });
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
        if original_pending && let Some(text) = outfit_feedback::refusal(&receipt) {
            self.states
                .chat
                .push_quest_feedback(request.command.game_session_id(), text);
        }
        // Already-owned outcomes suppress success speech, but retain the donor's
        // feedback. Only the original pending turn may deliver it, including an
        // unknown-ack retry; a historical receipt with no pending turn stays silent.
        if original_pending
            && receipt.disposition == UseDisposition::Committed
            && let Some(feedback) = receipt
                .effects
                .get("cosmetic")
                .and_then(|effect| effect.get("feedback"))
                .and_then(serde_json::Value::as_str)
        {
            self.states
                .chat
                .push_quest_feedback(request.command.game_session_id(), feedback);
        }
        drop(states);
        drop(runtime);
        if (receipt.fresh || original_pending)
            && receipt.disposition == UseDisposition::Committed
            && receipt.effects["cosmetic"]["consumed"].as_bool() == Some(true)
            && receipt.effects["cosmetic"]["source_item_id"]
                .as_u64()
                .is_some_and(|id| (CARRIED.reload[0]..=CARRIED.reload[1]).contains(&id))
        {
            self.host
                .reload_quest_copy(request.command.game_session_id())
                .await;
        }
        if receipt.disposition == UseDisposition::Committed
            && receipt.effects["cosmetic"]["consumed"].as_bool() == Some(true)
            && receipt.effects["cosmetic"]["source_item_id"]
                .as_u64()
                .is_some_and(|id| (CARRIED.recover[0]..=CARRIED.recover[1]).contains(&id))
        {
            self.host
                .recover_quest_session(request.command.game_session_id())
                .await;
        }
        Ok(UseOutcome {
            disposition: receipt.disposition,
            ..UseOutcome::rejected()
        })
    }
}

impl<H: ItemsHost> ItemsOwner<'_, '_, '_, '_, H> {
    /// A refused tool use only publishes feedback. Valid crystal placements
    /// continue through the exact world callback and its fenced mutation.
    #[allow(clippy::result_unit_err)]
    pub async fn bigfoot_tool_feedback(
        &self,
        request: QuestItemCommand,
        tool: &str,
        views: Option<
            &oteryn_gameplay_dispatch_core::gameplay_transport::item_view::SessionItemView,
        >,
        used_on: &oteryn_protocol_oteryn::world_object::MapUseTarget,
        target: Option<ItemKey>,
        inventory: &crate::durability::item_use::ItemUseInventory,
    ) -> Result<Option<UseDisposition>, ()> {
        let QuestItemCommand { actor, command } = request;
        use oteryn_protocol_oteryn::world_object::MapUseTarget;
        let appearance = match used_on {
            MapUseTarget::Object(target) => {
                let map = self.bundle_map().ok_or(())?;
                let view =
                    oteryn_gameplay_dispatch_core::gameplay_transport::world_map::MapViewSource {
                        overlay: &map.overlay,
                        facts: &map.facts,
                        content_generation: self
                            .active_generation
                            .ok_or(())?
                            .identity()
                            .client_artifact_digest(),
                        reset_epoch: self.reset_epoch,
                    };
                let Ok(resolved) =
                    oteryn_gameplay_dispatch_core::gameplay_transport::world_map::resolve_map_target(&view, target, |_| None::<()>)
                else {
                    return Ok(Some(UseDisposition::StaleState));
                };
                use crate::map::view::MapFacts;
                let pos = resolved.pos;
                let in_range = self
                    .runtime
                    .lock()
                    .await
                    .read_actor_position(actor)
                    .ok()
                    .and_then(|p| {
                        oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::native(
                            p.position(),
                        )
                    })
                    .is_some_and(|at| {
                        at.floor == pos.floor
                            && at.x.abs_diff(pos.x) <= 1
                            && at.y.abs_diff(pos.y) <= 1
                    });
                if !in_range {
                    return Ok(Some(UseDisposition::TooFar));
                }
                let appearance = map
                    .overlay
                    .base()
                    .tile(pos.x, pos.y, pos.floor)
                    .and_then(|base| {
                        base.ids()
                            .iter()
                            .zip(base.depths())
                            .filter(|(_, depth)| **depth == 0)
                            .nth(usize::from(resolved.ordinal))
                            .and_then(|(id, _)| map.facts.base_entry(pos, resolved.ordinal, *id))
                    })
                    .map(|facts| facts.appearance_id);
                let Some(appearance) = appearance else {
                    return Ok(None);
                };
                appearance
            }
            MapUseTarget::Item(handle) => {
                let Some(key) = target else {
                    return Ok(None);
                };
                let carried = inventory
                    .backpack
                    .iter()
                    .flat_map(|bag| {
                        std::iter::once(&bag.backpack)
                            .chain(bag.entries.iter().map(|entry| &entry.item))
                    })
                    .chain(inventory.nested.iter().map(|(_, entry)| &entry.item))
                    .chain(&inventory.equipment)
                    .find(|item| key == ItemKey::Instance(item.item_instance_id));
                if let Some(item) = carried {
                    oteryn_gameplay_dispatch_core::gameplay_transport::item_view::appearance_of(
                        &item.definition,
                    )
                } else {
                    let observation = if let Some(views) = views {
                        crate::gameplay_transport::item_look::observe_item(
                            self,
                            actor,
                            command.game_session_id,
                            command.item_fence,
                            views,
                            *handle,
                        )
                        .await
                        .map_err(oteryn_protocol_oteryn::item_look::ItemLookRefusal::from)
                    } else {
                        crate::gameplay_transport::item_look::observe_map_look(self, actor, key)
                            .await
                    };
                    let Ok((definition, _, distance)) = observation else {
                        return Ok(None);
                    };
                    if distance > 1 {
                        return Ok(Some(UseDisposition::TooFar));
                    }
                    oteryn_gameplay_dispatch_core::gameplay_transport::item_view::appearance_of(
                        &definition,
                    )
                }
            }
        };
        let repair = tool == CARRIED.repair;
        if repair && CARRIED.damaged.contains(&appearance) {
            return Ok(None);
        }
        let fence = command.item_fence.ok_or(())?;
        let snapshot = self
            .root
            .read_character_quest_state(self.character, fence.character_id)
            .await
            .map_err(|_| ())?;
        let catalogue = self.quest_catalogue.as_deref().ok_or(())?;
        let progress = |key: &str| {
            snapshot
                .tracks()
                .get(key)
                .copied()
                .or_else(|| catalogue.track(key).map(|t| t.initial))
        };
        let message = if repair
            && progress(&CARRIED.mission_crystal_keeper) == Some(CARRIED.repair_stage)
            && progress(&CARRIED.repaired_crystal_count)
                .is_some_and(|count| count < CARRIED.repair_limit)
        {
            &CARRIED.repair_message
        } else if !repair
            && progress(&CARRIED.mission_matchmaker) == Some(CARRIED.match_stage)
            && progress(&CARRIED.matchmaker_status).is_some_and(|status| status != CARRIED.matched)
            && progress(&CARRIED.matchmaker_id_needed).is_some_and(|id| id != i64::from(appearance))
        {
            &CARRIED.match_message
        } else {
            return Ok(None);
        };
        self.states
            .chat
            .push_quest_feedback(command.game_session_id, message);
        Ok(Some(UseDisposition::Rejected))
    }
}

impl<H: ItemsHost> ItemsOwner<'_, '_, '_, '_, H> {
    #[allow(clippy::result_unit_err)]
    pub async fn use_quest_corpse(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        target: ItemKey,
        intent: &UseIntent,
    ) -> Result<Option<UseOutcome>, ()> {
        use crate::durability::quest_state::QuestCause;
        use crate::durability::quest_state::QuestTransitionOutcome;
        use crate::durability::quest_state::QuestTransitionRequest;
        use crate::durability::reward_claim_mint::QuestRewardAdmission;
        use crate::durability::reward_claim_mint::quest_creature::QuestCreatureUseProof;
        use oteryn_gameplay_quests::quest::reward_callbacks;

        let (Some(catalogue), Some(native), Some(item_fence)) = (
            self.quest_catalogue.as_ref(),
            self.active_generation
                .and_then(|generation| generation.native_gameplay()),
            command.item_fence,
        ) else {
            return Ok(None);
        };
        let corpse = {
            let runtime = self.runtime.lock().await;
            match target {
                ItemKey::Entity(identity) => runtime.bound_corpse(identity),
                ItemKey::Instance(item) => runtime.visible_corpse_item(item),
                _ => None,
            }
        };
        // A body without contents is never bound (`kill_reward`, `source_plain_body`):
        // the map view shows its Ground item, so that durable item names it.
        let (body, production_key, revision_ref, plain_ground) = match (corpse, target) {
            (Some(corpse), _) => (
                corpse.item.item_instance_id,
                corpse.item.production_key,
                corpse.item.revision_ref,
                None,
            ),
            (None, ItemKey::Instance(item)) if !self.states.loop_ground.excludes_corpse(&item) => {
                let retry = oteryn_gameplay_dispatch_core::gameplay_transport::AdmissionRetryBudget::for_command(self.root);
                let Some(ground) = retry
                    .retry_command_guard(async || {
                        self.root
                            .read_ground_action_source(self.character, item_fence, item)
                            .await
                    })
                    .await
                    .map_err(|_| ())?
                else {
                    return Ok(None);
                };
                let definition = ground.definition().clone();
                (
                    item,
                    definition.production_key,
                    definition.revision_ref,
                    Some(ground),
                )
            }
            _ => return Ok(None),
        };
        let callbacks = reward_callbacks::resolved_callbacks(catalogue).map_err(|_| ())?;
        let mut matching = callbacks
            .iter()
            .filter(|callback| {
                callback.direct_corpse_use()
                    && callback.creature_target.as_deref().is_some_and(|race| {
                        native.reward_table().row(race).ok().is_some_and(|row| {
                            row.corpse_item.as_ref().is_some_and(|definition| {
                                definition.production_key == production_key
                                    && definition.revision_ref == revision_ref
                            })
                        })
                    })
            })
            .peekable();
        if matching.peek().is_none() {
            return Ok(None);
        }
        let outcome = |disposition| {
            Some(UseOutcome {
                disposition,
                ..UseOutcome::rejected()
            })
        };
        let callback = {
            let sessions = self.states.quest_sessions.lock().map_err(|_| ())?;
            let tracks = sessions
                .get(&command.game_session_id)
                .and_then(|session| session.copy.as_ref())
                .ok_or(())?
                .tracks();
            let mut eligible = matching.filter(|callback| {
                callback.storage.iter().all(|guard| {
                    tracks
                        .get(&guard.track)
                        .copied()
                        .or_else(|| catalogue.track(&guard.track).map(|track| track.initial))
                        .is_some_and(|value| (guard.minimum..=guard.maximum).contains(&value))
                }) && callback
                    .state_ops
                    .iter()
                    .all(|op| op.advisory_holds(catalogue, tracks))
                    && callback
                        .requires
                        .iter()
                        .all(|guard| guard.holds(catalogue, tracks))
            });
            let Some(callback) = eligible.next() else {
                return Ok(outcome(UseDisposition::Rejected));
            };
            if eligible.next().is_some() {
                return Ok(outcome(UseDisposition::Rejected));
            }
            callback
        };
        if plain_ground.is_none() && !self.states.corpse_is_stored(body).await {
            oteryn_gameplay_dispatch_core::gameplay_transport::command_write::park_unsaved_corpse();
            return Ok(outcome(UseDisposition::Rejected));
        }
        let ground = match plain_ground {
            Some(ground) => Some(ground),
            None => self
                .root
                .read_ground_action_source(self.character, item_fence, body)
                .await
                .map_err(|_| ())?,
        };
        let Some(ground) = ground else {
            return Ok(outcome(UseDisposition::StaleState));
        };
        let Some(permit) = self.host.optional_spell_lane_permit().await else {
            return Ok(outcome(UseDisposition::Rejected));
        };
        let Some(fence) = self
            .current_quest_fence(command.game_session_id)
            .await
            .map_err(|_| ())?
        else {
            return Ok(outcome(UseDisposition::StaleState));
        };
        if fence.item_fence() != item_fence {
            return Ok(outcome(UseDisposition::StaleState));
        }
        let command_ref = CommandRef::new(
            command.game_session_id,
            CommandId::new(command.command_id).map_err(|_| ())?,
        );
        let mut sequence = self.revision_sequencer.acquire(fence.character_id).await;
        let runtime = self.runtime.lock().await;
        {
            let states = self.states.spell_states.lock().await;
            if states.is_dead(actor) || !states.spell_idle(&runtime, actor, command.game_session_id)
            {
                return Ok(outcome(UseDisposition::Rejected));
            }
        }
        let Some(proof) = QuestCreatureUseProof::read_corpse(
            &runtime,
            actor,
            fence,
            command_ref,
            callback,
            intent,
            ground.quest_corpse_operand(),
            &permit,
        ) else {
            return Ok(outcome(UseDisposition::StaleState));
        };
        let weights = NativeItemWeights(native).with_wheel(self.premium_coordinator);
        let result = sequence
            .commit_quest_reward(
                self.root,
                self.character,
                self.holder,
                fence,
                QuestTransitionRequest {
                    transition_key: callback.key.clone(),
                    cause: QuestCause::Command(command_ref),
                },
                std::sync::Arc::clone(catalogue),
                QuestRewardAdmission {
                    selected_fish: None,
                    native,
                    weights: &weights,
                    fee_payment: None,
                    actor_conditions: None,
                    carried_use: None,
                    creature_use: Some(&proof),
                    peer_use: None,
                },
                &self.premium_coordinator,
            )
            .await
            .map_err(|_| ())?;
        if matches!(result, QuestTransitionOutcome::Committed(_)) {
            for line in &callback.reply {
                self.states.chat.publish_quest_speech(
                    &runtime,
                    actor,
                    command.game_session_id,
                    line,
                );
            }
            if let Ok(position) = runtime.read_actor_position(actor)
                && let Ok(mut states) = self.states.spell_states.try_lock()
            {
                for effect in callback
                    .magic_effects
                    .iter()
                    .filter_map(|cue| cue.effect_id())
                {
                    states.sounds.record_item_effect(
                        &runtime,
                        actor,
                        position.position(),
                        effect,
                        false,
                    );
                }
            }
        }
        drop(runtime);
        drop(sequence);
        drop(permit);
        if matches!(
            result,
            QuestTransitionOutcome::Committed(_) | QuestTransitionOutcome::AlreadyCommitted(_)
        ) {
            self.host
                .refresh_quest_session(command.game_session_id, false)
                .await;
            Ok(outcome(UseDisposition::Committed))
        } else {
            Ok(outcome(UseDisposition::Rejected))
        }
    }
}
