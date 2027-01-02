//! Mirror of `gameplay_transport::cosmetic_item_use` in `oteryn-gameplay-dispatch`.

use crate::durability::reward_claim_mint::quest_creature::QuestCreatureRequest;
use crate::foundation::{CommandId, CommandRef, ExactActorRef};
use crate::gameplay_transport::host::{QuestHost, QuestOwner};
use oteryn_gameplay_dispatch_core::gameplay_transport::channel_journal::Corpses;
use oteryn_gameplay_dispatch_core::gameplay_transport::connection::{UseCommand, UseOutcome};
use oteryn_gameplay_dispatch_core::gameplay_transport::cosmetic_item_use::{
    CARRIED, QuestItemCommand, TOOLS,
};
use oteryn_gameplay_dispatch_core::gameplay_transport::item_ref_admission::NativeItemWeights;
use oteryn_gameplay_dispatch_core::gameplay_transport::item_view::ItemKey;
use oteryn_protocol_oteryn::world_object::{UseDisposition, UseIntent};
pub mod capture_commit;
pub mod quest_targets;

impl<H: QuestHost> QuestOwner<'_, '_, '_, '_, H> {
    /// Ordinary carried quest tools borrow the same fenced quest/value owner as
    /// NPC exchanges. The selected instance and ingress remain in its input proof.
    /// Ordinary self-use admits registered disguises and the two fixed-target horns.
    /// Other carried actions keep their existing target and receipt owners.
    #[allow(clippy::result_unit_err)]
    pub async fn use_carried_item_disguise(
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

    #[allow(clippy::result_unit_err)]
    pub async fn use_carried_quest_item_targeted(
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

    #[allow(
        clippy::too_many_arguments,
        reason = "reuses an already resolved quest USE admission"
    )]
    #[allow(clippy::result_unit_err)]
    pub async fn use_carried_quest_item_selected(
        &self,
        request: QuestItemCommand,
        intent: &UseIntent,
        source: Option<ItemKey>,
        target: Option<ItemKey>,
        disguise_only: bool,
        prepared: Option<crate::gameplay_transport::quest_tool_use::CarriedQuestUseRead<'_>>,
        views: Option<
            &oteryn_gameplay_dispatch_core::gameplay_transport::item_view::SessionItemView,
        >,
    ) -> Result<Option<UseOutcome>, ()> {
        let QuestItemCommand { actor, command } = request;
        use crate::durability::character_progression::CharacterProgressionError;
        use crate::durability::quest_state::QuestCause;
        use crate::durability::quest_state::QuestTransitionOutcome;
        use crate::durability::quest_state::QuestTransitionRequest;
        use crate::durability::reward_claim_mint::QuestCarriedUse;
        use crate::durability::reward_claim_mint::QuestRewardAdmission;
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
            let receipt = oteryn_gameplay_dispatch_core::gameplay_transport::AdmissionRetryBudget::for_command(self.root)
                .retry_durability("carried_quest_selected_receipt", || async {
                    if oteryn_gameplay_dispatch_core::gameplay_transport::use_admission::is_fresh(command) {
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
                            Err(oteryn_gameplay_dispatch_core::gameplay_transport::command_write::repeat_cancelled_read(error))
                        }
                        result => Ok(result),
                    }
                })
                .await
                .map_err(|error| oteryn_gameplay_dispatch_core::gameplay_transport::command_write::record_prewrite_read_error(&error))?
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
                .host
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
            use crate::map::view::MapFacts;
            use crate::map::view::placement_key;
            use oteryn_protocol_oteryn::world_object::WorldObjectTarget;

            let callback = self.host.callback_content().iter().find(|callback| {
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
            if !oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::matches(
                map, callback, key,
            ) {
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
                    crate::gameplay_transport::quest_callbacks::QuestToolUse {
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
            let Some(_permit) = self.host.optional_spell_lane_permit().await else {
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
                oteryn_gameplay_dispatch_core::gameplay_transport::lock_runtime_and_spell_states(
                    &self.runtime,
                    &self.states.spell_states,
                )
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
                || oteryn_gameplay_dispatch_core::gameplay_transport::item_ref_admission::pinned_index(&runtime, self.active_generation)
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
            if let Some(duration) = rule.costume_duration_ms {
                let Some(current) = states.get(&runtime, actor, command.game_session_id) else {
                    return Err(());
                };
                let Ok(next) = crate::spell::actor_conditions::stage_item_costume(
                    current,
                    rule.appearance.into(),
                    duration.get(),
                    self.owner_now().get() / 1_000,
                ) else {
                    return Ok(Some(outcome(UseDisposition::Rejected)));
                };
                if !states.commit(&runtime, actor, command.game_session_id, next) {
                    return Err(());
                }
                map.facts
                    .emit_movement_speech(crate::map::facts::MovementSpeech {
                        speaker: actor,
                        position,
                        talk_type: rule.speech_type,
                        text: rule.use_text.to_owned(),
                        captured_name: None,
                    });
                states.owner_wake.notify_one();
                return Ok(Some(outcome(UseDisposition::Committed)));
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
        let Some(catalogue) = self.quest_catalogue.as_ref() else {
            return Ok(Some(outcome(UseDisposition::Rejected)));
        };
        let survey_position = self.carried_survey_position(actor, &bound).await?;
        let refused = crate::gameplay_transport::quest_tool_use::carried_refusal(&bound);
        let selected = {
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
            bound
                .into_iter()
                .filter(|c| {
                    crate::gameplay_transport::cosmetic_item_use::quest_targets::accepts(c, intent)
                        && crate::gameplay_transport::quest_tool_use::matches_carried_site(
                            c,
                            survey_position,
                        )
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
                })
                .cloned()
                .collect::<Vec<_>>()
        };
        let Ok(callback) = self.one_carried_callback(actor, intent, selected).await else {
            return Ok(Some(outcome(UseDisposition::Rejected)));
        };
        let Some(callback) = callback else {
            self.say_use_lines(command, refused);
            return Ok(Some(outcome(UseDisposition::Rejected)));
        };
        let Some(permit) = self.host.optional_spell_lane_permit().await else {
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
            oteryn_gameplay_dispatch_core::gameplay_transport::command_write::park_unsaved_corpse();
            return Ok(Some(outcome(UseDisposition::Rejected)));
        };
        // Reserve only the participants during the Character commit.
        let mut sequence = self.revision_sequencer.acquire(fence.character_id).await;
        let native = self
            .active_generation
            .and_then(|g| g.native_gameplay())
            .ok_or(())?;
        let creature = match crate::gameplay_transport::quest_tool_use::CreatureTurn::acquire(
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
        let weights = NativeItemWeights(native).for_admission(&self.0);
        let use_ = QuestCarriedUse {
            source,
            recipe_target,
            intent: encoded,
        };
        let samples_corpse = callback.corpse_target.is_some();
        let capture = callback
            .creature_target
            .as_deref()
            .filter(|_| callback.capture_creature)
            .map(|key| capture_commit::Capture {
                key,
                driven_out: callback.driven_out.as_ref(),
            });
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
        let farewell = crate::gameplay_transport::quest_tool_use::CreatureTurn::finish(
            creature, &result, capture,
        )
        .await?;
        if let Some(farewell) = farewell {
            let private = callback.driven_out.as_ref().is_some_and(|out| out.private);
            self.show_driven_out(
                farewell,
                &callback.magic_effects,
                private.then_some(command),
            );
        }
        drop(sequence);
        if matches!(result, QuestTransitionOutcome::Committed(_)) {
            self.apply_use_damage(actor, command, &callback.magic_effects)
                .await;
        }
        drop(permit);
        let disposition = if matches!(
            result,
            QuestTransitionOutcome::Committed(_) | QuestTransitionOutcome::AlreadyCommitted(_)
        ) {
            if samples_corpse {
                self.states.loop_ground.invalidate();
            }
            if matches!(result, QuestTransitionOutcome::Committed(_)) {
                self.say_use_lines(command, &callback.reply);
                self.show_use_cues(actor, &callback.magic_effects).await;
            }
            self.refresh_quest_session(command.game_session_id, false)
                .await;
            UseDisposition::Committed
        } else {
            if !samples_corpse {
                self.say_use_lines(command, &callback.failure_reply);
            }
            UseDisposition::Rejected
        };
        self.settle_reward_scripts(scripted, disposition).await;
        Ok(Some(outcome(disposition)))
    }
}
