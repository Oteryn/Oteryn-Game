//! USE cosmetic items through the shared item-action transaction and existing Premium owner.
pub(super) mod capture_commit;
pub(super) mod quest_targets;

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct ToolBindings {
    #[serde(rename = "capture")]
    _capture: serde::de::IgnoredAny,
    corpse_tool: String,
    #[serde(rename = "night_message")]
    _night_message: serde::de::IgnoredAny,
    #[serde(rename = "tracking")]
    _tracking: serde::de::IgnoredAny,
    thermometer: String,
    #[serde(rename = "melted")]
    _melted: serde::de::IgnoredAny,
    #[serde(rename = "report")]
    _report: serde::de::IgnoredAny,
}

// A malformed embedded record is a build defect.
#[allow(clippy::expect_used)]
static TOOLS: std::sync::LazyLock<ToolBindings> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../content/quests/tool-bindings.json"
    ))
    .expect("invalid embedded quests/tool-bindings.json")
});

#[cfg(test)]
#[test]
fn loads_tools() {
    assert!(!TOOLS.corpse_tool.is_empty() && !TOOLS.thermometer.is_empty());
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct CarriedItemUse {
    reload: [u64; 2],
    recover: [u64; 2],
    repair: String,
    matchmaker: String,
    damaged: [u16; 2],
    repair_stage: i64,
    repair_limit: i64,
    match_stage: i64,
    matched: i64,
    repair_message: String,
    match_message: String,
    horns: [String; 2],
    hotkeys: [String; 2],
    mission_crystal_keeper: String,
    repaired_crystal_count: String,
    mission_matchmaker: String,
    matchmaker_status: String,
    matchmaker_id_needed: String,
}

// A malformed embedded record is a build defect.
#[allow(clippy::expect_used)]
static CARRIED: std::sync::LazyLock<CarriedItemUse> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../content/quests/carried-item-use.json"
    ))
    .expect("invalid embedded quests/carried-item-use.json")
});

#[cfg(test)]
#[test]
fn loads_carried() {
    assert!(CARRIED.reload[0] <= CARRIED.reload[1] && CARRIED.recover[0] <= CARRIED.recover[1]);
}

use super::ComposedFreshAdmission;
use super::channel_journal::Corpses;
use super::connection::{UseCommand, UseOutcome};
use super::item_ref_admission::NativeItemWeights;
use super::item_view::ItemKey;
use super::spell_premium_coordinator::RegisteredSpellAccessOwner;
use crate::durability::consume_transform::{ConsumeTransformRequest, GroundActionContext};
use crate::durability::consume_transform_cosmetics::ItemCosmeticPremium;
use crate::durability::reward_claim_mint::quest_creature::QuestCreatureRequest;
use crate::foundation::{CommandId, CommandRef, ExactActorRef};
use crate::gameplay_transport::actor_spell::NoveltyEffectRequest;
use crate::gameplay_transport::spell_access_facts::CurrentSpellAccessOwner;
use oteryn_gameplay_items::novelty_items::{NoveltyEffects, NoveltyKind};
use oteryn_protocol_oteryn::world_object::{UseDisposition, UseIntent};

#[derive(Clone, Copy)]
pub(super) struct QuestItemCommand {
    pub(super) actor: ExactActorRef,
    pub(super) command: UseCommand,
}

impl ItemCosmeticPremium for RegisteredSpellAccessOwner {
    fn current(&self, account: [u8; 16]) -> bool {
        self.account_id() == Some(account) && self.premium_gate().premium_current()
    }
}

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn use_cosmetic_item_impl(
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
        if super::use_admission::rules_out(command, source, |definition| {
            oteryn_gameplay_items::item_cosmetics::rule(&definition.production_key).is_some()
        }) {
            return Ok(None);
        }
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
        let source = pending_source
            .or(match source {
                Some(ItemKey::Instance(id)) => Some(id),
                _ => None,
            })
            .unwrap_or([0; 16]);
        let request = ConsumeTransformRequest {
            command: command_ref,
            source,
            target: None,
            intent: encoded,
        };
        let outcome = |disposition| UseOutcome {
            disposition,
            ..UseOutcome::rejected()
        };
        let content = NativeItemWeights(native).with_suspended_imbuements(self, None);
        // The probe only reads a past receipt. Repeat an interrupted read before any
        // consumption or unlock is prepared; a failure here has issued nothing. Each
        // attempt takes the lane again, so nobody waits for it behind a busy holder.
        let (permit, replay) = super::AdmissionRetryBudget::for_command(self.root)
            .retry_durability("cosmetic_use_receipt", || async {
                let permit = self
                    .optional_spell_lane_permit()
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
                    .map_err(super::command_write::repeat_cancelled_read)?;
                Ok((permit, replay))
            })
            .await
            .map_err(|_| super::command_write::record_read_failed())?;
        if let Some(receipt) = replay.as_ref()
            && receipt.effects.get("cosmetic").is_some()
        {
            return self
                .finish_cosmetic_item(actor, &request, replay.ok_or(())?)
                .await
                .map(Some);
        }
        let inventory = self.use_inventory(fence).await.map_err(|_| ())?;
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
                .map_err(|_| ())?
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
                super::lock_runtime_and_spell_states(&self.runtime, &self.states.spell_states)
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
            self.session_account(command.game_session_id),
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
                super::lock_runtime_and_spell_states(&self.runtime, &self.states.spell_states)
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
            self.schedule_quest_refresh(command.game_session_id);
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
        .map_err(|_| ())?
        .ok_or(())?;
        self.finish_cosmetic_item(actor, &request, receipt)
            .await
            .map(Some)
    }

    pub(in crate::gameplay_transport) async fn finish_cosmetic_item(
        &self,
        actor: ExactActorRef,
        request: &ConsumeTransformRequest,
        receipt: crate::durability::consume_transform::ConsumeTransformResult,
    ) -> Result<UseOutcome, ()> {
        let (runtime, mut states) =
            super::lock_runtime_and_spell_states(&self.runtime, &self.states.spell_states).await;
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
            self.reload_quest_copy(request.command.game_session_id())
                .await;
        }
        if receipt.disposition == UseDisposition::Committed
            && receipt.effects["cosmetic"]["consumed"].as_bool() == Some(true)
            && receipt.effects["cosmetic"]["source_item_id"]
                .as_u64()
                .is_some_and(|id| (CARRIED.recover[0]..=CARRIED.recover[1]).contains(&id))
        {
            self.recover_quest_session(request.command.game_session_id())
                .await;
        }
        Ok(UseOutcome {
            disposition: receipt.disposition,
            ..UseOutcome::rejected()
        })
    }
}

impl ComposedFreshAdmission<'_, '_, '_> {
    /// Ordinary carried quest tools borrow the same fenced quest/value owner as
    /// NPC exchanges. The selected instance and ingress remain in its input proof.
    /// Ordinary self-use admits registered disguises and the two fixed-target horns.
    /// Other carried actions keep their existing target and receipt owners.
    pub(super) async fn use_carried_item_disguise(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        intent: &UseIntent,
        source: Option<ItemKey>,
    ) -> Result<Option<UseOutcome>, ()> {
        if intent.use_with.is_some()
            || intent.use_with_map_item.is_some()
            || intent.use_with_position.is_some()
        {
            return Ok(None);
        }
        self.use_carried_quest_item_selected(
            QuestItemCommand { actor, command },
            intent,
            source,
            None,
            true,
            None,
            None,
        )
        .await
    }

    pub(super) async fn use_carried_quest_item_targeted(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        intent: &UseIntent,
        source: Option<ItemKey>,
        target: Option<ItemKey>,
    ) -> Result<Option<UseOutcome>, ()> {
        self.use_carried_quest_item_selected(
            QuestItemCommand { actor, command },
            intent,
            source,
            target,
            false,
            None,
            None,
        )
        .await
    }

    /// A refused tool use only publishes feedback. Valid crystal placements
    /// continue through the exact world callback and its fenced mutation.
    async fn bigfoot_tool_feedback(
        &self,
        request: QuestItemCommand,
        tool: &str,
        views: Option<&super::item_view::SessionItemView>,
        used_on: &oteryn_protocol_oteryn::world_object::MapUseTarget,
        target: Option<ItemKey>,
        inventory: &crate::durability::item_use::ItemUseInventory,
    ) -> Result<Option<UseDisposition>, ()> {
        let QuestItemCommand { actor, command } = request;
        use oteryn_protocol_oteryn::world_object::MapUseTarget;
        let appearance = match used_on {
            MapUseTarget::Object(target) => {
                let map = self.bundle_map().ok_or(())?;
                let view = super::world_map::MapViewSource {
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
                    super::world_map::resolve_map_target(&view, target, |_| None::<()>)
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
                    .and_then(|p| super::quest_callbacks::native(p.position()))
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
                    super::item_view::appearance_of(&item.definition)
                } else {
                    let observation = if let Some(views) = views {
                        super::item_look::observe_item(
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
                        super::item_look::observe_map_look(self, actor, key).await
                    };
                    let Ok((definition, _, distance)) = observation else {
                        return Ok(None);
                    };
                    if distance > 1 {
                        return Ok(Some(UseDisposition::TooFar));
                    }
                    super::item_view::appearance_of(&definition)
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

    #[allow(
        clippy::too_many_arguments,
        reason = "reuses an already resolved quest USE admission"
    )]
    pub(super) async fn use_carried_quest_item_selected(
        &self,
        request: QuestItemCommand,
        intent: &UseIntent,
        source: Option<ItemKey>,
        target: Option<ItemKey>,
        disguise_only: bool,
        prepared: Option<super::quest_tool_use::CarriedQuestUseRead<'_>>,
        views: Option<&super::item_view::SessionItemView>,
    ) -> Result<Option<UseOutcome>, ()> {
        let QuestItemCommand { actor, command } = request;
        use crate::durability::character_progression::CharacterProgressionError;
        use crate::durability::quest_state::{
            QuestCause, QuestTransitionOutcome, QuestTransitionRequest,
        };
        use crate::durability::reward_claim_mint::{QuestCarriedUse, QuestRewardAdmission};
        use oteryn_gameplay_quests::quest::reward_callbacks;
        let Some(item_fence) = command.item_fence else {
            return Ok(None);
        };
        if !matches!(
            item_fence.runtime_scope,
            crate::foundation::RuntimeScopeRefV1::Channel { .. }
        ) {
            return Ok(None);
        }
        let outcome = |disposition| UseOutcome {
            disposition,
            ..UseOutcome::rejected()
        };
        let (command_ref, encoded, inventory) = if let Some(prepared) = prepared {
            (prepared.command, prepared.encoded, Some(prepared.inventory))
        } else {
            let command_ref = CommandRef::new(
                command.game_session_id,
                CommandId::new(command.command_id).map_err(|_| ())?,
            );
            let encoded = oteryn_protocol_oteryn::world_object::encode_item_use_intent(intent)
                .map_err(|_| ())?;
            // The same receipt read as `use_carried_quest_item`: it precedes every write of
            // this owner and meets the holder the previous owner is still returning.
            let receipt = super::AdmissionRetryBudget::for_command(self.root)
                .retry_durability("carried_quest_selected_receipt", || async {
                    if super::use_admission::is_fresh(command) {
                        return Ok(Ok(None));
                    }
                    match self
                        .root
                        .reconcile_quest_carried_use(
                            self.character,
                            item_fence.character_id,
                            command_ref,
                            encoded.clone(),
                        )
                        .await
                    {
                        Err(CharacterProgressionError::Unavailable(error)) => {
                            Err(super::command_write::repeat_cancelled_read(error))
                        }
                        result => Ok(result),
                    }
                })
                .await
                .map_err(|error| super::command_write::record_prewrite_read_error(&error))?
                .map_err(|_| ())?;
            if let Some(matches) = receipt {
                if matches {
                    self.resume_carried_quest_creature(command_ref, actor)
                        .await?;
                }
                if matches && intent.use_with_map_item.is_some() {
                    self.states.loop_ground.invalidate();
                    self.refresh_quest_session(command.game_session_id, false)
                        .await;
                }
                return Ok(Some(outcome(if matches {
                    UseDisposition::Committed
                } else {
                    UseDisposition::Rejected
                })));
            }
            (command_ref, encoded, None)
        };
        let source = match (&intent.target, source) {
            (
                oteryn_protocol_oteryn::world_object::UseTarget::Item(_),
                Some(ItemKey::Instance(item)),
            ) => Some(item),
            (oteryn_protocol_oteryn::world_object::UseTarget::ItemByDefinition(_), None) => None,
            _ => return Ok(None),
        };
        let retained;
        let inventory = match inventory {
            Some(inventory) => inventory,
            None => {
                let Ok(read) = self.use_inventory(item_fence).await else {
                    return Ok(None);
                };
                retained = read;
                &*retained
            }
        };
        if disguise_only
            && let Some(answer) = self
                .use_item_script(actor, command, intent, source, inventory)
                .await
        {
            return Ok(Some(answer));
        }
        let source = match source {
            Some(source) => source,
            None => match self
                .quest_hotkey_source(actor, command, intent, inventory)
                .await
            {
                Some(source) => source,
                None => return Ok(None),
            },
        };
        let Some(item) = inventory
            .backpack
            .iter()
            .flat_map(|bag| bag.entries.iter().map(|entry| &entry.item))
            .chain(inventory.nested.iter().map(|(_, entry)| &entry.item))
            .chain(inventory.equipment.iter().filter(|item| {
                intent.use_with_map_item.is_some()
                    && item.definition.production_key == TOOLS.corpse_tool
            }))
            .find(|item| item.item_instance_id == source)
        else {
            return Ok(None);
        };
        let tool = item.definition.production_key.as_str();
        if (tool == CARRIED.repair || tool == CARRIED.matchmaker)
            && let Some(used_on) = &intent.use_with_map_item
            && let Some(disposition) = self
                .bigfoot_tool_feedback(request, tool, views, used_on, target, inventory)
                .await?
        {
            return Ok(Some(outcome(disposition)));
        }
        // Recipe receipts remain replayable after both inventory handles retire.
        // Fresh map tools and unowned World targets belong to their existing owner.
        if matches!(
            intent.use_with_map_item.as_ref(),
            Some(oteryn_protocol_oteryn::world_object::MapUseTarget::Item(_))
        ) && !matches!(target, Some(ItemKey::Instance(_)))
        {
            return Ok(None);
        }
        let source = item.item_instance_id;
        if disguise_only && CARRIED.horns.contains(&item.definition.production_key) {
            use crate::map::view::{MapFacts, placement_key};
            use oteryn_protocol_oteryn::world_object::WorldObjectTarget;

            let callback = self.callback_content().iter().find(|callback| {
                callback.fixed_horn_target()
                    && callback.item_on_target.as_ref().is_some_and(|tool| {
                        tool.selected_instance && tool.item == item.definition.production_key
                    })
            });
            let Some(callback) = callback else {
                return Ok(None);
            };
            let pos = callback.selector.position.ok_or(())?;
            let ordinal = callback
                .selector
                .ordinal
                .and_then(|o| u8::try_from(o).ok())
                .ok_or(())?;
            let key = placement_key(
                crate::map::overlay::TilePos {
                    x: pos.x,
                    y: pos.y,
                    floor: pos.floor,
                },
                ordinal,
            )
            .ok_or(())?;
            let map = self.bundle_map().ok_or(())?;
            if !super::quest_callbacks::matches(map, callback, key) {
                return Ok(Some(outcome(UseDisposition::NothingToUse)));
            }
            let mut placement = map.overlay.base().digest().to_vec();
            placement.extend_from_slice(&key.to_be_bytes());
            let target = WorldObjectTarget {
                placement,
                expected_revision: map.facts.object_revision(key),
            };
            return Ok(self
                .use_quest_callback_with_tool(
                    actor,
                    command,
                    map,
                    &target,
                    super::quest_callbacks::QuestToolUse {
                        tool_definition: Some(tool),
                        selected_tool: Some((source, encoded)),
                        ..Default::default()
                    },
                )
                .await);
        }
        if disguise_only
            && matches!(
                intent.target,
                oteryn_protocol_oteryn::world_object::UseTarget::ItemByDefinition(_)
            )
            && (tool == TOOLS.thermometer
                || CARRIED.hotkeys.contains(&item.definition.production_key))
        {
            return Box::pin(self.use_carried_quest_item(
                actor,
                command,
                intent,
                Some(ItemKey::Instance(source)),
                None,
                views,
                false,
            ))
            .await;
        }
        if let Some(rules) =
            oteryn_gameplay_quests::quest::item_disguises::rules().filter(|rules| {
                rules
                    .iter()
                    .any(|rule| rule.item == item.definition.production_key)
            })
        {
            // This source is retained. No quest transition, value grant or receipt is
            // invented for an action that only changes the live appearance conflict.
            if intent.use_with.is_some()
                || intent.use_with_map_item.is_some()
                || intent.use_with_position.is_some()
                || !self
                    .states
                    .player_trades
                    .physical(command.game_session_id, Some(source))
            {
                return Ok(Some(outcome(UseDisposition::Rejected)));
            }
            let Some(_permit) = self.optional_spell_lane_permit().await else {
                return Ok(Some(outcome(UseDisposition::Rejected)));
            };
            let _slot = self
                .revision_sequencer
                .acquire(item_fence.character_id)
                .await;
            // DROP, MOVE, EQUIP and trade share this exclusive scope lane. The
            // preliminary route lookup predates it, so re-prove exact custody here.
            let retained = self
                .root
                .read_item_use_inventory(self.character, self.holder, item_fence)
                .await
                .map_err(|_| ())?;
            if !retained
                .backpack
                .iter()
                .flat_map(|bag| bag.entries.iter().map(|entry| &entry.item))
                .chain(retained.nested.iter().map(|(_, entry)| &entry.item))
                .any(|current| {
                    current.item_instance_id == source && current.definition == item.definition
                })
            {
                return Ok(Some(outcome(UseDisposition::Rejected)));
            }
            let copy = self
                .root
                .read_character_quest_state(self.character, item_fence.character_id)
                .await
                .map_err(|_| ())?;
            let Some(catalogue) = self.quest_catalogue.as_ref() else {
                return Ok(Some(outcome(UseDisposition::Rejected)));
            };
            let mut eligible = rules.iter().filter(|rule| {
                rule.item == item.definition.production_key
                    && copy
                        .tracks()
                        .get(&rule.track)
                        .copied()
                        .or_else(|| catalogue.track(&rule.track).map(|track| track.initial))
                        == Some(rule.required)
                    && rule
                        .requires
                        .iter()
                        .all(|required| required.holds(catalogue, copy.tracks()))
            });
            let rule = eligible.next();
            if eligible.next().is_some() {
                return Ok(Some(outcome(UseDisposition::Rejected)));
            }
            if self
                .current_quest_fence(command.game_session_id)
                .await
                .map_err(|_| ())?
                .is_none_or(|fence| fence.item_fence() != item_fence)
            {
                return Ok(Some(outcome(UseDisposition::Rejected)));
            }
            let Some(native) = self
                .active_generation
                .and_then(|generation| generation.native_gameplay())
            else {
                return Err(());
            };
            let (runtime, mut states) =
                super::lock_runtime_and_spell_states(&self.runtime, &self.states.spell_states)
                    .await;
            if !runtime
                .player_control_facts(actor, command.game_session_id)
                .is_ok_and(|facts| facts.control_loss.is_none())
                || !runtime
                    .bound_attacker_lease(actor, command.game_session_id)
                    .is_ok_and(|lease| {
                        lease.character_id().as_bytes() == item_fence.character_id.as_bytes()
                            && lease.generation() == item_fence.character_lease_generation
                    })
                || runtime.binding().runtime_scope() != item_fence.runtime_scope
                || runtime.binding().scope_generation() != item_fence.scope_ownership_generation
                || super::item_ref_admission::pinned_index(&runtime, self.active_generation)
                    .is_none()
                || states.is_dead(actor)
                || !states.spell_idle(&runtime, actor, command.game_session_id)
                || !self
                    .states
                    .player_trades
                    .physical(command.game_session_id, Some(source))
            {
                return Ok(Some(outcome(UseDisposition::Rejected)));
            }
            // Crystal returns true even outside the quest stage, with no effect.
            let Some(rule) = rule else {
                return Ok(Some(outcome(UseDisposition::Committed)));
            };
            let Some(map) = self.bundle_map() else {
                return Err(());
            };
            let at = runtime
                .read_actor_position(actor)
                .map_err(|_| ())?
                .position();
            let position = crate::map::overlay::TilePos {
                x: u16::try_from(at.x).map_err(|_| ())?,
                y: u16::try_from(at.y).map_err(|_| ())?,
                floor: i8::try_from(-at.floor).map_err(|_| ())?,
            };
            if map.overlay.runtime_scope() != runtime.binding().runtime_scope()
                || map
                    .overlay
                    .base()
                    .tile(position.x, position.y, position.floor)
                    .is_none()
            {
                return Ok(Some(outcome(UseDisposition::Rejected)));
            }
            if rule.activation.is_some_and(|required| {
                required.x != position.x
                    || required.y != position.y
                    || required.floor != position.floor
            }) {
                return Ok(Some(outcome(UseDisposition::Rejected)));
            }
            let appearance = format!("oteryn:item.tibia.i{}", rule.appearance);
            if native
                .item_index()
                .and_then(|index| index.definition_ref("Item", &appearance, "definition-r1"))
                .is_none()
                || native
                    .spell_appearances()
                    .and_then(|appearances| appearances.for_item(&appearance, "definition-r1"))
                    .is_none()
            {
                return Ok(Some(outcome(UseDisposition::Rejected)));
            }
            let Some(definition) =
                crate::foundation::ConditionDefinition::new_permanent_item_outfit(&rule.key, 1)
                    .and_then(|definition| {
                        definition.with_item_appearance(
                            &appearance,
                            "definition-r1",
                            native.source_digest(),
                        )
                    })
            else {
                return Err(());
            };
            let Some(current) = states.get(&runtime, actor, command.game_session_id) else {
                return Err(());
            };
            let mut next = current.clone();
            let mut conditions = current.owned_conditions().clone();
            let decision = oteryn_simulation_determinism::GameplayDecisionRoot::from_bytes(
                native.source_digest(),
            );
            let facts = crate::foundation::ApplicationFacts {
                now: self.owner_now().get(),
                base_speed: 1,
                mana_shield_capacity: 0,
                target_reentry_protected: false,
                source_reentry_protected: false,
                target_is_player: true,
                decision_root: &decision,
                occurrence: oteryn_simulation_determinism::DecisionOccurrenceId::from_bytes(
                    [0; 16],
                ),
            };
            let changed = match conditions.apply(
                &definition,
                None,
                crate::foundation::ConditionSourceKind::SelfUse,
                &[],
                &facts,
            ) {
                Ok(_) => true,
                Err(crate::domain::condition::ConditionRefusal::KeptCurrent) => false,
                Err(_) => return Ok(Some(outcome(UseDisposition::Rejected))),
            };
            if changed {
                next.apply_batch_conditions(current.owned_conditions(), &conditions)
                    .map_err(|_| ())?;
                next.advance_batch_revision().map_err(|_| ())?;
                if !states.commit(&runtime, actor, command.game_session_id, next) {
                    return Err(());
                }
            }
            map.facts
                .emit_movement_speech(crate::map::facts::MovementSpeech {
                    speaker: actor,
                    position,
                    talk_type: rule.speech_type,
                    text: rule.use_text.to_owned(),
                    captured_name: None,
                });
            map.facts.emit_movement_effect(position, rule.use_effect);
            states.owner_wake.notify_one();
            return Ok(Some(outcome(UseDisposition::Committed)));
        }
        if disguise_only {
            return Ok(None);
        }
        let recipe_target = match target {
            Some(ItemKey::Instance(id))
                if id != source
                    && inventory
                        .backpack
                        .iter()
                        .flat_map(|bag| bag.entries.iter().map(|entry| &entry.item))
                        .chain(inventory.nested.iter().map(|(_, entry)| &entry.item))
                        .any(|item| item.item_instance_id == id) =>
            {
                Some(id)
            }
            Some(ItemKey::Instance(_)) if intent.use_with_map_item.is_some() => None,
            Some(_) => return Ok(None),
            None => None,
        };
        let target_item = recipe_target.and_then(|selected| {
            inventory
                .backpack
                .iter()
                .flat_map(|bag| bag.entries.iter().map(|entry| &entry.item))
                .chain(inventory.nested.iter().map(|(_, entry)| &entry.item))
                .find(|item| item.item_instance_id == selected)
        });
        if recipe_target.is_some() && target_item.is_none() {
            return Ok(None);
        }
        let Some(catalogue) = self.quest_catalogue.as_deref() else {
            return Ok(None);
        };
        let callbacks = reward_callbacks::resolved_callbacks(catalogue).map_err(|_| ())?;
        let bound = callbacks
            .iter()
            .filter(|callback| callback.corpse_transform().is_none())
            .filter(|c| c.carried_item.as_deref() == Some(&item.definition.production_key))
            .filter(|c| {
                c.carried_target.as_deref()
                    == target_item.map(|item| item.definition.production_key.as_str())
            })
            .collect::<Vec<_>>();
        if bound.is_empty() {
            return Ok(None);
        }
        // The selected callback below owns the target arm. Ground corpses are
        // not carried recipe inputs; their current custody is read after selection.
        if intent.use_with_position.is_some()
            || recipe_target.is_some_and(|id| {
                !self
                    .states
                    .player_trades
                    .physical(command.game_session_id, Some(id))
            })
            || !self
                .states
                .player_trades
                .physical(command.game_session_id, Some(source))
        {
            return Ok(Some(outcome(UseDisposition::Rejected)));
        }
        {
            let (runtime, states) =
                super::lock_runtime_and_spell_states(&self.runtime, &self.states.spell_states)
                    .await;
            if states.is_dead(actor) || !states.spell_idle(&runtime, actor, command.game_session_id)
            {
                return Ok(Some(outcome(UseDisposition::Rejected)));
            }
        }
        let Some(catalogue) = self.quest_catalogue.as_ref() else {
            return Ok(Some(outcome(UseDisposition::Rejected)));
        };
        let survey_position = self.carried_survey_position(actor, &bound).await?;
        let callback = {
            let sessions = self.states.quest_sessions.lock().map_err(|_| ())?;
            let tracks = sessions
                .get(&command.game_session_id)
                .and_then(|s| s.copy.as_ref())
                .ok_or(())?
                .tracks();
            let eligible =
                |storage: &[oteryn_gameplay_quests::quest::world_callbacks::Storage]| {
                    storage.iter().all(|s| {
                        tracks
                            .get(&s.track)
                            .copied()
                            .or_else(|| catalogue.track(&s.track).map(|t| t.initial))
                            .is_some_and(|v| (s.minimum..=s.maximum).contains(&v))
                    })
                };
            let mut selected = bound.into_iter().filter(|c| {
                quest_targets::accepts(c, intent)
                    && super::quest_tool_use::matches_carried_site(c, survey_position)
                    && reward_callbacks::fresh_carried_source(c, catalogue, tracks)
                    && eligible(&c.storage)
                    && c.requires.iter().all(|r| r.holds(catalogue, tracks))
                    && c.state_ops
                        .iter()
                        .all(|op| op.advisory_holds(catalogue, tracks))
                    && c.participants.iter().all(|p| {
                        eligible(&p.storage)
                            && p.state_ops
                                .iter()
                                .all(|op| op.advisory_holds(catalogue, tracks))
                    })
            });
            let Some(callback) = selected.next() else {
                return Ok(Some(outcome(UseDisposition::Rejected)));
            };
            if selected.next().is_some() {
                return Ok(Some(outcome(UseDisposition::Rejected)));
            }
            callback.clone()
        };
        let Some(permit) = self.optional_spell_lane_permit().await else {
            return Ok(Some(outcome(UseDisposition::Rejected)));
        };
        let fence = self
            .current_quest_fence(command.game_session_id)
            .await
            .map_err(|_| ())?
            .ok_or(())?;
        if fence.item_fence() != item_fence {
            return Ok(Some(outcome(UseDisposition::Rejected)));
        }
        let peer = if callback.peer_requires.is_some() {
            match self.quest_peer_use(actor, command, intent).await {
                Ok(peer) => peer,
                Err(()) => return Ok(Some(outcome(UseDisposition::Rejected))),
            }
        } else {
            None
        };
        let corpse_operand = if callback.fresh_corpse {
            let Some(ItemKey::Instance(item)) = target else {
                return Ok(Some(outcome(UseDisposition::Rejected)));
            };
            let Some(ground) = self
                .root
                .read_ground_action_source(self.character, item_fence, item)
                .await
                .map_err(|_| ())?
            else {
                return Ok(Some(outcome(UseDisposition::StaleState)));
            };
            Some(ground.quest_corpse_operand())
        } else {
            None
        };
        if !self
            .survey_allows_use(actor, command, callback.survey.as_ref())
            .await?
        {
            return Ok(Some(outcome(UseDisposition::Committed)));
        }
        let Some(scripted) = self
            .admit_reward_scripts(&callback.key, actor, command_ref, intent)
            .await
        else {
            return Ok(Some(outcome(UseDisposition::Rejected)));
        };
        // Some of these uses take the corpse with what is in it. The lane is held, so the use is
        // tried again while loot from it is unsaved.
        let used: Vec<_> = match target {
            Some(ItemKey::Instance(id)) => vec![id],
            _ => Vec::new(),
        };
        let Some(_corpse_write) = self.states.corpse_write(Corpses::These(&used)) else {
            super::command_write::park_unsaved_corpse();
            return Ok(Some(outcome(UseDisposition::Rejected)));
        };
        // Reserve only the participants during the Character commit.
        let mut sequence = self.revision_sequencer.acquire(fence.character_id).await;
        let native = self
            .active_generation
            .and_then(|g| g.native_gameplay())
            .ok_or(())?;
        let creature = match super::quest_tool_use::CreatureTurn::acquire(
            self,
            QuestCreatureRequest {
                actor,
                fence,
                command: command_ref,
                callback: &callback,
                intent,
            },
            match target {
                Some(ItemKey::Instance(id)) => Some(id),
                _ => None,
            },
            corpse_operand,
            &permit,
        )
        .await
        {
            Ok(turn) => turn,
            Err(disposition) => return Ok(Some(outcome(disposition))),
        };
        let weights = NativeItemWeights(native).for_admission(self);
        let use_ = QuestCarriedUse {
            source,
            recipe_target,
            intent: encoded,
        };
        let samples_corpse = callback.corpse_target.is_some();
        let capture_key = callback
            .creature_target
            .as_deref()
            .filter(|_| callback.capture_creature);
        let result = sequence
            .commit_quest_reward(
                self.root,
                self.character,
                self.holder,
                fence,
                QuestTransitionRequest {
                    transition_key: callback.key,
                    cause: QuestCause::Command(command_ref),
                },
                std::sync::Arc::clone(catalogue),
                QuestRewardAdmission {
                    selected_fish: None,
                    native,
                    weights: &weights,
                    fee_payment: None,
                    actor_conditions: None,
                    carried_use: Some(&use_),
                    creature_use: creature.as_ref().and_then(|turn| turn.proof()),
                    peer_use: peer.as_ref(),
                },
                &self.premium_coordinator,
            )
            .await
            .map_err(|_| ())?;
        super::quest_tool_use::CreatureTurn::finish(creature, &result, capture_key).await?;
        drop(sequence);
        drop(permit);
        let disposition = if matches!(
            result,
            QuestTransitionOutcome::Committed(_) | QuestTransitionOutcome::AlreadyCommitted(_)
        ) {
            if samples_corpse {
                self.states.loop_ground.invalidate();
            }
            if callback.survey.is_some() && matches!(result, QuestTransitionOutcome::Committed(_)) {
                for line in &callback.reply {
                    self.states
                        .chat
                        .push_quest_feedback(command.game_session_id, line);
                }
            }
            self.refresh_quest_session(command.game_session_id, false)
                .await;
            UseDisposition::Committed
        } else {
            UseDisposition::Rejected
        };
        self.settle_reward_scripts(scripted, disposition).await;
        Ok(Some(outcome(disposition)))
    }
}

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn use_quest_corpse(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        target: ItemKey,
        intent: &UseIntent,
    ) -> Result<Option<UseOutcome>, ()> {
        use crate::durability::quest_state::{
            QuestCause, QuestTransitionOutcome, QuestTransitionRequest,
        };
        use crate::durability::reward_claim_mint::{
            QuestRewardAdmission, quest_creature::QuestCreatureUseProof,
        };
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
                let retry = super::AdmissionRetryBudget::for_command(self.root);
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
            super::command_write::park_unsaved_corpse();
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
        let Some(permit) = self.optional_spell_lane_permit().await else {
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
            self.refresh_quest_session(command.game_session_id, false)
                .await;
            Ok(outcome(UseDisposition::Committed))
        } else {
            Ok(outcome(UseDisposition::Rejected))
        }
    }
}
