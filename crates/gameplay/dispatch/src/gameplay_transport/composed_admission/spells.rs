use super::*;
use crate::gameplay_transport::actor_spell::native_combat_cast::CastCaller;
use crate::gameplay_transport::channel_journal::Unsaved;
use crate::gameplay_transport::owner_copy::Part;

enum CastFeedback<'a> {
    Chat,
    Core { chat_selected: bool },
    Parameter(&'a mut Option<oteryn_protocol_oteryn::actor_spell_v2::ParameterSpellCastResult>),
}

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(in crate::gameplay_transport) async fn cast_actor_spell(
        &self,
        actor: ExactActorRef,
        game_session_id: GameSessionId,
        command_id: u64,
        intent: actor_spell::SpellCastIntent,
    ) -> actor_spell::SpellCastOutcome {
        if self.staff_muted(game_session_id).await {
            return actor_spell::SpellCastOutcome::rejected();
        }
        if let Some(outcome) = self
            .cast_durable_stance(actor, game_session_id, command_id, &intent)
            .await
        {
            return outcome;
        }
        let now = self.owner_now();
        let runtime = self.runtime.lock().await;
        let mut states = self.states.spell_states.lock().await;
        actor_spell::cast_in_channel(
            &runtime,
            &mut states,
            self.spells,
            actor,
            game_session_id,
            command_id,
            &intent,
            now,
        )
    }

    pub(in crate::gameplay_transport) async fn complete_actor_spell(
        &self,
        actor: ExactActorRef,
        game_session_id: GameSessionId,
        command_id: u64,
        intent: actor_spell::SpellCastIntent,
    ) -> Option<actor_spell::SpellCastOutcome> {
        self.complete_actor_spell_with_chat(actor, game_session_id, command_id, intent, None)
            .await
    }

    pub(in crate::gameplay_transport) async fn complete_actor_spell_with_chat(
        &self,
        actor: ExactActorRef,
        game_session_id: GameSessionId,
        command_id: u64,
        intent: actor_spell::SpellCastIntent,
        chat_selected: Option<bool>,
    ) -> Option<actor_spell::SpellCastOutcome> {
        let outcome = if let Some(chat_selected) = chat_selected {
            self.cast_spell_dispatch_with_parameter(
                actor,
                game_session_id,
                command_id,
                intent,
                None,
                CastFeedback::Core { chat_selected },
            )
            .await
        } else {
            self.cast_spell_dispatch(actor, game_session_id, command_id, intent)
                .await
        };
        if outcome.is_some() {
            self.settle_pacified_target(actor, game_session_id).await;
        }
        outcome
    }

    pub(in crate::gameplay_transport) async fn complete_parameter_spell(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        command_id: u64,
        intent: oteryn_protocol_oteryn::actor_spell_v2::ParameterSpellCastIntent,
    ) -> Option<(
        actor_spell::SpellCastOutcome,
        Option<oteryn_protocol_oteryn::actor_spell_v2::ParameterSpellCastResult>,
    )> {
        let mut result = None;
        let outcome = self
            .cast_spell_dispatch_with_parameter(
                actor,
                session,
                command_id,
                intent.intent,
                Some(&intent),
                CastFeedback::Parameter(&mut result),
            )
            .await?;
        self.settle_pacified_target(actor, session).await;
        Some((outcome, result))
    }

    pub(in crate::gameplay_transport) async fn cast_spell_dispatch(
        &self,
        actor: ExactActorRef,
        game_session_id: GameSessionId,
        command_id: u64,
        intent: actor_spell::SpellCastIntent,
    ) -> Option<actor_spell::SpellCastOutcome> {
        self.cast_spell_dispatch_with_parameter(
            actor,
            game_session_id,
            command_id,
            intent,
            None,
            CastFeedback::Chat,
        )
        .await
    }

    async fn cast_spell_dispatch_with_parameter(
        &self,
        actor: ExactActorRef,
        game_session_id: GameSessionId,
        command_id: u64,
        intent: actor_spell::SpellCastIntent,
        parameter: Option<&oteryn_protocol_oteryn::actor_spell_v2::ParameterSpellCastIntent>,
        feedback: CastFeedback<'_>,
    ) -> Option<actor_spell::SpellCastOutcome> {
        if intent.target == actor_spell::SpellTarget::SelfOrigin
            && (intent.aim_at_target
                || !self.spells.indexed(intent.spell).is_some_and(
                    actor_spell::native_combat_cast::ordinary_combat::permits_self_origin,
                ))
        {
            command_refused(command_id, "cast_self_origin");
            return Some(actor_spell::SpellCastOutcome::rejected());
        }
        // Convert once before all ordinary, native combat and world-item consumers.
        let mut intent = intent;
        if let actor_spell::SpellTarget::Position(position) = &mut intent.target {
            position.floor = self.runtime_floor(position.floor);
        }
        // Magic Rope and Find Fiend use the parameter cast owner without text.
        let implicit = self.spells.source_indexed(intent.spell).and_then(|(spell, _)| {
            let intent = if actor_spell::is_find_fiend(spell) {
                actor_spell::SpellCastIntent {
                    target: actor_spell::SpellTarget::None,
                    aim_at_target: false,
                    ..intent
                }
            } else if matches!(&spell.execution, crate::spell::Execution::NativeProfile(profile)
                if profile.spell()["execution"]["native_behavior"]["key"].as_str() == Some("vertical_move"))
            {
                intent
            } else {
                return None;
            };
            Some(oteryn_protocol_oteryn::actor_spell_v2::ParameterSpellCastIntent {
                intent,
                parameter: None,
            })
        });
        let parameter = parameter.or(implicit.as_ref());
        let find_fiend = self
            .spells
            .indexed(intent.spell)
            .is_some_and(actor_spell::is_find_fiend);
        let missing_fiend_feedback = find_fiend
            && matches!(feedback, CastFeedback::Core { chat_selected }
                if !(chat_selected && self.states.chat.knows(game_session_id)));
        // A payable Find Fiend proves the durable mute together with its
        // receipt. The no-feedback route still checks the sanction first.
        let staff_muted = if missing_fiend_feedback {
            let Some(muted) = self.observe_staff_mute(game_session_id).await else {
                CastCaller::Foreground.keep_pending("staff_mute", "unavailable");
                return None;
            };
            muted
        } else {
            !find_fiend && self.staff_muted(game_session_id).await
        };
        if staff_muted {
            command_refused(command_id, "cast_staff_muted");
            return Some(actor_spell::SpellCastOutcome::rejected());
        }
        // CHAT-0 §6: a muted character cannot cast any spell.
        if let Some(outcome) = self
            .states
            .chat
            .muted_cast(game_session_id, self.owner_now())
        {
            return Some(outcome);
        }
        // CONDITIONS-0 §3.5: the condition gates answer next, ahead of every dispatcher.
        let (gated, fiend_origin) = {
            let (runtime, states, _) = self.lock_spell_cast_owners(false).await;
            let gated = actor_spell::condition_gated_cast(
                &runtime,
                &states,
                self.spells,
                actor,
                game_session_id,
                &intent,
                self.owner_now(),
            );
            let fiend_origin = if find_fiend {
                runtime.read_actor_position(actor).ok()
            } else {
                None
            };
            (gated, fiend_origin)
        };
        if let Some(gate) = gated {
            // §7: the typed gate stays in the operator log; the wire answer is `REJECTED`.
            operator_event(&format!(
                "event=spell_cast_condition_gated gate={}",
                gate.key()
            ));
            return Some(actor_spell::SpellCastOutcome::rejected());
        }
        if missing_fiend_feedback {
            return Some(actor_spell::SpellCastOutcome {
                refusal_detail: None,
                disposition: actor_spell::SpellCastDisposition::NotAvailable,
                vitals: None,
            });
        }
        if find_fiend && fiend_origin.is_none() {
            command_refused(command_id, "cast_find_fiend_origin");
            return Some(actor_spell::SpellCastOutcome::rejected());
        }
        if let Some(conjure) = self
            .spells
            .source_indexed(intent.spell)
            .filter(|(spell, _)| spell.aggressive)
            .map(|(spell, _)| matches!(spell.execution, crate::spell::Execution::Conjure { .. }))
        {
            let (mut runtime, states, _) = self.lock_spell_cast_owners(false).await;
            // Do not replace a retained commit's result with a new protection-zone refusal.
            let in_protection_zone = states.get(&runtime, actor, game_session_id).is_some()
                && !states.has_pending_spell_commit(actor, game_session_id)
                && actor_spell::qualified_protection_zone(
                    &mut runtime,
                    self.movement_cells(),
                    actor,
                ) == Some(true);
            // Crystal 201189f8 spells.cpp:433,439 checks the stairhop exhaust before the zone.
            if states
                .get(&runtime, actor, game_session_id)
                .is_some_and(|state| {
                    state
                        .cooldowns
                        .group_ready_at(oteryn_gameplay_spell_rules::cast::STAIRHOP_COOLDOWN_KEY)
                        .is_some_and(|until| self.owner_now() < until)
                })
            {
                return Some(actor_spell::SpellCastOutcome {
                    refusal_detail: None,
                    disposition:
                        oteryn_protocol_oteryn::actor_spell::SpellCastDisposition::CoolingDown,
                    vitals: None,
                });
            }
            if in_protection_zone {
                drop(states);
                drop(runtime);
                use oteryn_protocol_oteryn::tutorial_notices::TutorialNotice;
                self.states.tutorial_sessions.notice(
                    game_session_id,
                    TutorialNotice::StatusText(
                        "This action is not permitted in a protection zone.".into(),
                    ),
                );
                // A conjure continues: the item writer refuses a black skull first, without
                // detail, and reports the protection zone itself otherwise.
                if !conjure {
                    return Some(actor_spell::SpellCastOutcome {
                        refusal_detail: Some(
                            oteryn_protocol_oteryn::actor_spell::SpellCastRefusalDetail::ProtectionZone,
                        ),
                        ..actor_spell::SpellCastOutcome::rejected()
                    });
                }
            }
        }
        let conjures = self
            .spells
            .source_indexed(intent.spell)
            .is_some_and(|(spell, _)| actor_spell::grants_items(spell));
        if conjures
            && parameter.is_none()
            && let Some(outcome) =
                Box::pin(self.grant_from_memory(actor, game_session_id, command_id, &intent)).await
        {
            return Some(outcome);
        }
        // A stored cast takes its reagent from the rows, and fills the stacks that they show. The
        // wait comes before every lane.
        let _writing = if conjures {
            // A cast that is committed already only fetches its result.
            let committed = self
                .states
                .spell_states
                .lock()
                .await
                .has_pending_spell_commit(actor, game_session_id);
            let unsaved = if committed {
                Unsaved::Overtake
            } else {
                self.save_items_of(game_session_id).await;
                Unsaved::RefuseAny
            };
            let writing = self
                .states
                .server_item_write(game_session_id, Part::Worn, unsaved);
            if writing.is_none() {
                // Nothing ran yet: the cast is repeated once the save is through.
                crate::gameplay_transport::flag_busy(
                    crate::gameplay_transport::HolderBusy::deadline(),
                );
                command_refused(command_id, "cast_items_unsaved");
                return Some(actor_spell::SpellCastOutcome::rejected());
            }
            writing
        } else {
            None
        };
        // A cast that memory can answer needs neither of the reads below, nor a lane.
        let from_memory =
            parameter.is_none() && !conjures && self.may_cast_from_memory(game_session_id, &intent);
        let known_access = if from_memory {
            let budget = AdmissionRetryBudget::for_command(self.root);
            let access = self
                .refresh_and_apply_spell_access_with_budget(actor, game_session_id, Some(&budget))
                .await;
            let cast = Box::pin(self.cast_from_memory(
                actor,
                game_session_id,
                command_id,
                &intent,
                &access,
            ))
            .await;
            if let Some(outcome) = cast {
                self.party_spell_feedback(game_session_id, &intent, &outcome);
                return Some(outcome);
            }
            Some(access)
        } else {
            None
        };
        // A stored cast reads the gear from the rows.
        if self.states.owes_worn(game_session_id) {
            self.save_items_of(game_session_id).await;
            if self.states.owes_worn(game_session_id) {
                // Nothing ran yet: the cast is repeated once the save is through.
                crate::gameplay_transport::flag_busy(
                    crate::gameplay_transport::HolderBusy::deadline(),
                );
                command_refused(command_id, "cast_worn_unsaved");
                return Some(actor_spell::SpellCastOutcome::rejected());
            }
        }
        // Both steps below can wait for a lane that another writer holds. Like the cast's own
        // lane wait, theirs ends with the command's holder window.
        let lane_deadline = crate::gameplay_transport::operation_deadline(
            crate::gameplay_transport::COMMAND_HOLDER_WINDOW,
        );
        if !crate::durability::with_holder_deadline(
            lane_deadline,
            self.ensure_source_map_initialized(),
        )
        .await
        {
            let (Some(content), Ok(command)) = (
                self.active_generation
                    .and_then(|active| active.native_gameplay()),
                crate::foundation::CommandId::new(command_id),
            ) else {
                CastCaller::Foreground.keep_pending("source_map", "not_initialized");
                return None;
            };
            let command = crate::foundation::CommandRef::new(game_session_id, command);
            return match self
                .refuse_unstarted_native_cast("source_map", actor, command, content)
                .await
            {
                actor_spell::NativeCastDispatch::Outcome(outcome) => Some(outcome),
                _ => None,
            };
        }
        if self
            .active_generation
            .and_then(|active| active.native_gameplay())
            .is_some()
        {
            let _ = crate::durability::with_holder_deadline(
                lane_deadline,
                self.refresh_source_party_presence(actor, game_session_id),
            )
            .await;
        }
        // This explicit unavailable producer grants no commercial, Wheel or
        // control benefit. A configured authenticated owner replaces this port.
        // A busy holder is waited for, within the command's holder window: without its reads a
        // Premium spell would be refused as if the account had no Premium.
        let access = if let Some(access) = known_access {
            access
        } else {
            let access_budget = AdmissionRetryBudget::for_command(self.root);
            self.refresh_and_apply_spell_access_with_budget(
                actor,
                game_session_id,
                Some(&access_budget),
            )
            .await
        };
        if let Some(parameter) = parameter {
            let dispatch = self
                .cast_parameters_at(
                    actor,
                    game_session_id,
                    command_id,
                    parameter,
                    &access,
                    fiend_origin,
                )
                .await;
            let outcome = match dispatch.cast {
                actor_spell::NativeCastDispatch::Outcome(outcome) => outcome,
                actor_spell::NativeCastDispatch::Pending => return None,
                actor_spell::NativeCastDispatch::NotApplicable => actor_spell::SpellCastOutcome {
                    refusal_detail: None,
                    disposition: actor_spell::SpellCastDisposition::NotAvailable,
                    vitals: None,
                },
                actor_spell::NativeCastDispatch::RuneRefused(_) => {
                    command_refused(command_id, "cast_rune_refused");
                    actor_spell::SpellCastOutcome::rejected()
                }
            };
            if let CastFeedback::Parameter(wire_result) = feedback {
                *wire_result = dispatch.result;
            } else if let Some(feedback) = dispatch.result.and_then(|result| result.feedback)
                && !feedback.text.is_empty()
            {
                self.states
                    .chat
                    .push_party_spell_feedback(game_session_id, &feedback.text);
            }
            return Some(outcome);
        }
        match self
            .cast_native_familiar(
                actor,
                game_session_id,
                command_id,
                &intent,
                &access,
                CastCaller::Foreground,
            )
            .await
        {
            actor_spell::NativeCastDispatch::Outcome(outcome) => return Some(outcome),
            actor_spell::NativeCastDispatch::Pending => return None,
            actor_spell::NativeCastDispatch::RuneRefused(_) => {
                command_refused(command_id, "cast_rune_refused");
                return Some(actor_spell::SpellCastOutcome::rejected());
            }
            actor_spell::NativeCastDispatch::NotApplicable => (),
        }
        match self
            .cast_world_items(actor, game_session_id, command_id, &intent, &access)
            .await
        {
            actor_spell::NativeCastDispatch::Outcome(outcome) => return Some(outcome),
            actor_spell::NativeCastDispatch::Pending => return None,
            actor_spell::NativeCastDispatch::RuneRefused(_) => {
                command_refused(command_id, "cast_rune_refused");
                return Some(actor_spell::SpellCastOutcome::rejected());
            }
            actor_spell::NativeCastDispatch::NotApplicable => (),
        }
        match self
            .cast_native_combat(actor, game_session_id, command_id, &intent, &access)
            .await
        {
            actor_spell::NativeCastDispatch::Outcome(outcome) => {
                self.party_spell_feedback(game_session_id, &intent, &outcome);
                Some(outcome)
            }
            actor_spell::NativeCastDispatch::Pending => None,
            actor_spell::NativeCastDispatch::RuneRefused(_) => {
                command_refused(command_id, "cast_rune_refused");
                Some(actor_spell::SpellCastOutcome::rejected())
            }
            actor_spell::NativeCastDispatch::NotApplicable => {
                let outcome = self
                    .cast_spell(actor, game_session_id, command_id, intent)
                    .await;
                if self
                    .states
                    .spell_states
                    .lock()
                    .await
                    .has_pending_spell_commit(actor, game_session_id)
                {
                    CastCaller::Foreground.keep_pending("cast_spell", "original_unsettled");
                    None
                } else {
                    Some(outcome)
                }
            }
        }
    }

    /// PARAM-CAST-WIRE-1: speech is another input to the common cast dispatcher. The
    /// admitted CHAT_V1 route carries its private feedback without allocating a v2 command.
    pub(in crate::gameplay_transport) async fn complete_chat_intent(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        command_id: u64,
        intent: &oteryn_protocol_oteryn::chat::ChatIntent,
    ) -> Option<(
        oteryn_protocol_oteryn::chat::ChatIntentResult,
        Option<actor_spell::SpellCastOutcome>,
    )> {
        use oteryn_protocol_oteryn::chat::{
            ChatDisposition, ChatIntent, ChatIntentResult, ChatSpeechMode,
        };
        let spoken = match intent {
            ChatIntent::Say {
                mode: ChatSpeechMode::Say,
                text,
            } => self.spells.spoken(text),
            _ => None,
        };
        let Some(spoken) = spoken else {
            let result = self.chat_speak(actor, session, command_id, intent).await;
            if result.disposition == ChatDisposition::Muted
                && !self.persist_chat_mute(session).await
            {
                return None;
            }
            if result.disposition == ChatDisposition::ChatUnavailable
                && (self
                    .states
                    .npc_conversations
                    .local_greeting_pending(session, command_id)
                    || self
                        .states
                        .npc_conversations
                        .quest_dialogue_pending(session)?)
            {
                return None;
            }
            if result.disposition == ChatDisposition::Muted
                && !self.persist_chat_mute(session).await
            {
                return None;
            }
            return Some((result, None));
        };
        if let Some(refused) = self.states.chat.pre_gate(session, intent, self.owner_now()) {
            if refused.disposition == ChatDisposition::Muted
                && !self.persist_chat_mute(session).await
            {
                return None;
            }
            return Some((refused, None));
        }
        let index = (1..=self.spells.source_len())
            .filter_map(|index| {
                u32::try_from(index)
                    .ok()
                    .and_then(std::num::NonZeroU32::new)
            })
            .find(|index| {
                self.spells
                    .indexed(*index)
                    .is_some_and(|spell| spell.key == spoken.spell.key)
            })?;
        let cast = actor_spell::SpellCastIntent {
            spell: index,
            target: actor_spell::SpellTarget::None,
            aim_at_target: false,
        };
        let parameter = matches!(
            spoken.spell.carrier,
            crate::spell::Carrier::Instant {
                takes_parameter: true,
                ..
            }
        )
        .then_some(
            oteryn_protocol_oteryn::actor_spell_v2::ParameterSpellCastIntent {
                intent: cast,
                parameter: spoken.parameter,
            },
        );
        let outcome = self
            .cast_spell_dispatch_with_parameter(
                actor,
                session,
                command_id,
                cast,
                parameter.as_ref(),
                CastFeedback::Chat,
            )
            .await?;
        self.settle_pacified_target(actor, session).await;
        let disposition = if outcome.disposition == actor_spell::SpellCastDisposition::Cast {
            ChatDisposition::Ok
        } else {
            ChatDisposition::Rejected
        };
        Some((
            ChatIntentResult {
                disposition,
                wait_seconds: 0,
            },
            Some(outcome),
        ))
    }

    /// ATTACK-0 §4 (as amended by #2106): a cast that applied `pacified` to its caster clears
    /// the caster's held target before the intent's completion is answered.
    pub(in crate::gameplay_transport) async fn settle_pacified_target(
        &self,
        actor: ExactActorRef,
        game_session_id: GameSessionId,
    ) {
        let runtime = self.runtime.lock().await;
        let states = self.states.spell_states.lock().await;
        self.states.attack.lock().await.settle_pacified_target(
            &runtime,
            &states,
            actor,
            game_session_id,
        );
    }
}
