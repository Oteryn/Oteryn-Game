//! Ship/carpet confirmations feed the same travel hold and relocation used by Newhaven.
use super::*;
use crate::content::npc_catalogue::travel::TravelRoute;
use crate::durability::item_fee_burn::{FeeBurnCause, FeeBurnRequest, FeeChangeFacts};
use crate::durability::npc_travel::detour::PASSAGE;
use crate::durability::npc_travel::{PaidTravelRequest, TRAVEL_RULES, TravelRefusal};
use crate::gameplay_transport::npc_command::dialogue::services::TEXT as LINES;
use crate::map::view::MapFacts;
use oteryn_protocol_oteryn::npc_service::{NpcConversation, NpcConversationState};
use oteryn_simulation_determinism::SemanticTimeMicros;

pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::newhaven_travel::paid::Prompt;
use oteryn_gameplay_dispatch_core::gameplay_transport::newhaven_travel::paid::contains_whole_keyword;

#[path = "paid_travel/detour.rs"]
mod detour;
#[path = "paid_travel/diversion.rs"]
mod diversion;
#[path = "paid_travel/ghostship.rs"]
mod ghostship;
#[path = "paid_travel/quest_confirmation.rs"]
mod quest_confirmation;
#[path = "paid_travel/route_dialogue.rs"]
mod route_dialogue;

fn open_conversation(npc: EntityRef) -> NpcConversation {
    NpcConversation {
        open: Some((npc, NpcConversationState::Open)),
        lines: Vec::new(),
    }
}

fn departure_line(route: &TravelRoute) -> &'static str {
    if let Ok(rule) = PASSAGE.as_ref()
        && rule.applies(route)
    {
        rule.departure
    } else if route.is_transfer_platform() {
        LINES.paid_travel_platform
    } else if [TRAVEL_RULES.harlow, TRAVEL_RULES.harlow_return].contains(&route.service.as_str()) {
        LINES.paid_travel_harlow
    } else {
        LINES.paid_travel_sails
    }
}

fn refusal(intent: &NpcTalkIntent, cause: TravelRefusal) -> npc_command::NpcTalkOutcome {
    let line = match cause {
        TravelRefusal::HoneymoonIneligible => LINES.paid_travel_honeymoon,
        TravelRefusal::SinbeardCheese => LINES.paid_travel_sinbeard,
        TravelRefusal::UnavailableRoute => LINES.paid_travel_unavailable,
        TravelRefusal::PremiumRequired => LINES.paid_travel_premium,
        TravelRefusal::ScarabCheese { carpet: true } => LINES.paid_travel_cheese,
        TravelRefusal::ScarabCheese { carpet: false } => LINES.paid_travel_stench,
        TravelRefusal::CombatBlocked => LINES.paid_travel_blood,
        TravelRefusal::Exhausted => LINES.paid_travel_wait,
        TravelRefusal::ArrivalPending => LINES.paid_travel_arrival,
        TravelRefusal::StaleQuote => LINES.paid_travel_expired,
        TravelRefusal::TransferRestricted => LINES.paid_travel_transfer,
        TravelRefusal::InsufficientFunds => LINES.paid_travel_funds,
    };
    npc_command::NpcConversations::bank_reply(intent, line.into())
}

impl<H: NpcHost> NpcOwner<'_, '_, '_, '_, H> {
    pub async fn follow_npc_session(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        shown: Option<EntityRef>,
    ) -> Option<npc_command::NpcUpdate> {
        let mut runtime = self.runtime.lock().await;
        let conversations = self.host.npc_conversations();
        let chat = self.host.chat();
        let mut update = conversations.follow(chat, &runtime, session, shown);
        chat.face_newest_customer(&mut runtime, session);
        if let Ok(mut prompts) = self.host.newhaven_travel().paid_prompts.lock()
            && let Some(prompt) = prompts.get(&session)
        {
            let npc = prompt.npc;
            let intent = NpcTalkIntent {
                npc_actor: npc,
                text: String::new(),
            };
            if prompt.is_live(self.host.owner_now().get())
                && conversations
                    .current_npc(chat, &runtime, actor, session, &intent)
                    .as_ref()
                    == Some(&prompt.context)
            {
                if let Some((shown_npc, state)) = update
                    .as_mut()
                    .and_then(|update| update.conversation.as_mut())
                    .and_then(|conversation| conversation.open.as_mut())
                    && *shown_npc == npc
                {
                    *state = NpcConversationState::Confirming;
                }
            } else {
                prompts.remove(&session);
                // Ordinary follow already reports a closed or changed NPC. The
                // same focused NPC needs an explicit correction out of Confirming.
                if shown == Some(npc) {
                    update
                        .get_or_insert_default()
                        .conversation
                        .get_or_insert_with(|| open_conversation(npc));
                }
            }
        }
        update
    }

    pub async fn resume_paid_travel(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
    ) -> Option<npc_command::NpcTalkOutcome> {
        let (changed, npc, line) = {
            let holds = self.host.newhaven_travel().holds.lock().ok()?;
            let held = holds.get(&command.game_session_id)?;
            if held.frozen.command.command_id().get() != command.command_id {
                return None;
            }
            let Departure::Paid(request) = &held.route else {
                return None;
            };
            (
                held.frozen.fare > 0 || request.sail_pass_content_digest.is_some(),
                held.npc,
                departure_line(&request.route),
            )
        };
        let result = self
            .host
            .reconcile_newhaven_travel(actor, command.game_session_id)
            .await;
        let intent = NpcTalkIntent {
            npc_actor: npc,
            text: String::new(),
        };
        Some(match result {
            Some(TravelOutcome::Completed) => {
                let mut outcome = npc_command::NpcConversations::bank_reply(&intent, line.into());
                outcome.inventory_changed = changed;
                if let Some(conversation) = outcome.conversation.as_mut() {
                    conversation.open = None;
                }
                outcome
            }
            Some(TravelOutcome::Refused(cause)) => refusal(&intent, cause),
            None => npc_command::NpcTalkOutcome {
                unknown: true,
                ..npc_command::NpcTalkOutcome::only(NpcIntentDisposition::Rejected)
            },
        })
    }
    pub fn has_pending_paid_decline(
        &self,
        command: UseCommand,
        intent: &NpcTalkIntent,
        context: &(u64, u64, String),
        received_at: SemanticTimeMicros,
    ) -> bool {
        let text = intent.text.to_ascii_lowercase();
        let Some(fence) = command.item_fence else {
            return false;
        };
        let Some(entry) = self
            .host
            .chat()
            .npc_talk()
            .and_then(|book| book.get(&context.2))
        else {
            return false;
        };
        self.host
            .newhaven_travel()
            .paid_prompts
            .lock()
            .is_ok_and(|prompts| {
                prompts.get(&command.game_session_id).is_some_and(|prompt| {
                    prompt.matches_confirmation(intent.npc_actor, context, fence, received_at.get())
                        && entry
                            .travel_decline(&prompt.route.route.key, &text)
                            .is_some()
                })
            })
    }

    pub(super) async fn paid_travel_talk(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        intent: &NpcTalkIntent,
        mut ordinary: npc_command::NpcTalkOutcome,
        received_at: SemanticTimeMicros,
    ) -> npc_command::NpcTalkOutcome {
        let session = command.game_session_id;
        let text = intent.text.trim().to_ascii_lowercase();

        let dead = ordinary.disposition == NpcIntentDisposition::Ok
            && !ordinary.unknown
            && self.host.spell_states().lock().await.is_dead(actor);
        let (context, routes, fence, previous, source_confirmation) = {
            let runtime = self.runtime.lock().await;
            let previous = match self.host.newhaven_travel().paid_prompts.lock() {
                Ok(mut prompts) => prompts.remove(&session),
                Err(_) => return ordinary,
            };
            let conversations = self.host.npc_conversations();
            let chat = self.host.chat();
            if ordinary.conversation.is_none()
                && let Some(prompt) = &previous
            {
                let update = conversations
                    .follow(chat, &runtime, session, Some(prompt.npc))
                    .unwrap_or_default();
                ordinary.conversation = Some(
                    update
                        .conversation
                        .unwrap_or_else(|| open_conversation(prompt.npc)),
                );
                ordinary.window = ordinary.window.or(update.window);
            }
            if ordinary.disposition != NpcIntentDisposition::Ok || ordinary.unknown || dead {
                return ordinary;
            }
            let Some(context) = conversations.current_npc(chat, &runtime, actor, session, intent)
            else {
                return ordinary;
            };
            let Some(book) = chat.npc_talk() else {
                return ordinary;
            };
            let Some(entry) = book.get(&context.2) else {
                return ordinary;
            };
            if entry.travel_routes.is_empty()
                || (context.2 == crate::gameplay_transport::npc_command::RASCALIO
                    && npc_command::service_context::live_npc(
                        &runtime,
                        actor,
                        session,
                        intent.npc_actor,
                    )
                    .is_none_or(|npc| {
                        (npc.position.x, npc.position.y, npc.position.floor)
                            != TRAVEL_RULES.rascalio_cell
                    }))
            {
                return ordinary;
            }
            let Some(fence) = command.item_fence else {
                return ordinary;
            };
            if let Some(mut prompt) = previous
                .as_ref()
                .filter(|p| p.cash_alternative.is_some())
                .cloned()
                && text == "no"
                && prompt.matches_confirmation(intent.npc_actor, &context, fence, received_at.get())
                && let Some(fare) = prompt.cash_alternative.take()
            {
                let line = PaidTravelRequest::cash_offer(&prompt.route, fare);
                prompt.fare = fare;
                prompt.opened = received_at.get();
                let Ok(mut prompts) = self.host.newhaven_travel().paid_prompts.lock() else {
                    return ordinary;
                };
                prompts.insert(session, prompt);
                return npc_command::NpcConversations::reply_with_state(
                    intent,
                    line,
                    NpcConversationState::Confirming,
                );
            }
            if let Some(prompt) = &previous
                && prompt.introduce_passage
                && text.contains("no")
                && prompt.matches_confirmation(intent.npc_actor, &context, fence, received_at.get())
            {
                return npc_command::NpcConversations::reply_with_state(
                    intent,
                    LINES.paid_travel_decline_transfer.into(),
                    NpcConversationState::Open,
                );
            }
            if let Some(prompt) = &previous
                && text == "no"
                && PaidTravelRequest::is_haunted_darashia(&prompt.route)
                && prompt.matches_confirmation(intent.npc_actor, &context, fence, received_at.get())
            {
                return npc_command::NpcConversations::reply_with_state(
                    intent,
                    ghostship::DECLINE.into(),
                    NpcConversationState::Open,
                );
            }
            let source_confirmation = previous
                .as_ref()
                .is_some_and(|prompt| prompt.matches_source_confirmation(&text));
            if let Some(prompt) = previous.as_ref()
                && !source_confirmation
                && prompt.matches_confirmation(intent.npc_actor, &context, fence, received_at.get())
                && let Some(decline) = entry.travel_decline(&prompt.route.route.key, &text)
            {
                let ungreet = decline.ungreet;
                if ungreet
                    && !self.host.chat().engaged(session).is_some_and(|npc| {
                        npc.placement_identity() == intent.npc_actor.identity
                            && npc.actor_local_generation() == intent.npc_actor.generation
                            && self.host.chat().end_engagement(session, npc)
                    })
                {
                    return ordinary;
                }
                if decline.reset_topic {
                    npc_command::catalogue::reset_travel_topic(
                        self.host.npc_conversations(),
                        session,
                        &context,
                    );
                }
                let name = self.host.chat().speaker_name(session).unwrap_or_default();
                let window = if ungreet {
                    self.host.npc_conversations().close_window(session, None)
                } else {
                    ordinary.window
                };
                return npc_command::NpcTalkOutcome {
                    conversation: Some(NpcConversation {
                        open: (!ungreet).then_some((intent.npc_actor, NpcConversationState::Open)),
                        lines: decline
                            .reply
                            .iter()
                            .map(|line| {
                                oteryn_gameplay_npc::quest_greetings::render_player_name(
                                    line, &name,
                                )
                            })
                            .collect(),
                    }),
                    window,
                    ..npc_command::NpcTalkOutcome::only(NpcIntentDisposition::Ok)
                };
            }
            let mut routes = entry.travel_routes.clone();
            if context.2 == crate::gameplay_transport::npc_command::CAPTAIN_WAVERIDER {
                routes.retain(|route| {
                    let cell = match route.route.key.as_str() {
                        key if key == TRAVEL_RULES.ticket_route => TRAVEL_RULES.ticket_cell,
                        key if key == TRAVEL_RULES.treasure_route => TRAVEL_RULES.treasure_cell,
                        _ => return true,
                    };
                    npc_command::service_context::at_placement(
                        &runtime,
                        actor,
                        session,
                        intent.npc_actor,
                        cell,
                    )
                });
            }
            (context, routes, fence, previous, source_confirmation)
        };
        if previous.as_ref().is_some_and(|prompt| {
            prompt.route.crystal_callback
                && prompt.npc == intent.npc_actor
                && prompt.context == context
        }) && (contains_whole_keyword(&text, "no") || contains_whole_keyword(&text, "cancel"))
        {
            return ordinary;
        }
        let callback_confirmation = previous
            .as_ref()
            .is_some_and(|prompt| prompt.route.crystal_callback)
            && contains_whole_keyword(&text, "yes");
        let remembered = if context.2 == crate::gameplay_transport::npc_command::CAPTAIN_TIBERIUS
            && (text == "passage"
                || routes
                    .iter()
                    .any(|route| route.return_origin.is_some() && route.matches_keyword(&text)))
        {
            let Some(requirement) = routes.iter().find_map(|route| route.return_origin.as_ref())
            else {
                return refusal(intent, TravelRefusal::UnavailableRoute);
            };
            let Ok(Some(current)) = self.current_quest_fence(session).await else {
                return refusal(intent, TravelRefusal::StaleQuote);
            };
            if current.item_fence() != fence {
                return refusal(intent, TravelRefusal::StaleQuote);
            }
            match self
                .root
                .npc_travel_last_port(self.character, self.holder, current, requirement)
                .await
            {
                Ok(Some(origin)) => Some(origin),
                Ok(None) => return refusal(intent, TravelRefusal::UnavailableRoute),
                Err(_) => {
                    return npc_command::NpcTalkOutcome {
                        unknown: true,
                        ..npc_command::NpcTalkOutcome::only(NpcIntentDisposition::Rejected)
                    };
                }
            }
        } else {
            None
        };
        let detour = self.detour_step(
            command,
            intent,
            &context,
            &routes,
            previous.as_ref(),
            received_at,
        );
        let route = routes.iter().find(|route| {
            if let Some(origin) = remembered.as_deref() {
                return (text == "passage" || route.matches_keyword(&text))
                    && route
                        .return_origin
                        .as_ref()
                        .is_some_and(|gate| gate.return_from == origin);
            }
            let trigger = route.route.key.replace('_', " ");
            if route.crystal_callback {
                contains_whole_keyword(&text, &trigger)
            } else {
                route.matches_keyword(&text)
            }
        });
        let mut prompt = if let detour::Step::Reply(reply) = detour {
            return reply;
        } else if let detour::Step::Sail(prompt) = detour {
            *prompt
        } else if text == "yes" || source_confirmation || (route.is_none() && callback_confirmation)
        {
            let Some(mut prompt) = previous else {
                return ordinary;
            };
            if !prompt.matches_confirmation(intent.npc_actor, &context, fence, received_at.get()) {
                return refusal(intent, TravelRefusal::StaleQuote);
            }
            if PaidTravelRequest::is_haunted_darashia(&prompt.route)
                && !prompt.ghostship_warning_acknowledged
            {
                prompt.ghostship_warning_acknowledged = true;
                prompt.opened = received_at.get();
                let Ok(mut prompts) = self.host.newhaven_travel().paid_prompts.lock() else {
                    return ordinary;
                };
                prompts.insert(session, prompt);
                return npc_command::NpcConversations::reply_with_state(
                    intent,
                    ghostship::WARNING.into(),
                    NpcConversationState::Confirming,
                );
            }
            if prompt.route.is_transfer_platform() && !prompt.departure_confirmed {
                prompt.departure_confirmed = true;
                prompt.opened = self.host.owner_now().get();
                let Ok(mut prompts) = self.host.newhaven_travel().paid_prompts.lock() else {
                    return ordinary;
                };
                prompts.insert(session, prompt);
                return npc_command::NpcConversations::reply_with_state(
                    intent,
                    LINES.paid_travel_leave_world.into(),
                    NpcConversationState::Confirming,
                );
            }
            if prompt.introduce_passage {
                prompt.introduce_passage = false;
                prompt.opened = received_at.get();
                let line = LINES.paid_travel_charter.render([&prompt.fare]);
                let Ok(mut prompts) = self.host.newhaven_travel().paid_prompts.lock() else {
                    return ordinary;
                };
                prompts.insert(session, prompt);
                return npc_command::NpcConversations::reply_with_state(
                    intent,
                    line,
                    NpcConversationState::Confirming,
                );
            }
            if prompt.route.service == TRAVEL_RULES.jack_fate
                && prompt.route.route.key == TRAVEL_RULES.storm_route
            {
                // Crystal 201189f8, npc/jack_fate.lua:86–99. The warning and the
                // second confirmation are part of the same fenced conversation.
                let Some(storm) = prompt.storm_roll else {
                    let Some(roll) = self.host.newhaven_travel().roll_jack_fate_storm() else {
                        return refusal(intent, TravelRefusal::UnavailableRoute);
                    };
                    prompt.storm_roll = Some(roll);
                    let Ok(mut prompts) = self.host.newhaven_travel().paid_prompts.lock() else {
                        return ordinary;
                    };
                    prompts.insert(session, prompt);
                    return npc_command::NpcConversations::reply_with_state(
                        intent,
                        LINES.paid_travel_storm.into(),
                        NpcConversationState::Confirming,
                    );
                };
                // The pending travel request seals the selected arrival for reconciliation.
                if storm
                    && self
                        .host
                        .session_premium_gate(session)
                        .await
                        .premium_current()
                {
                    // Tibia's Goroma passage starts at level 20. Apply the
                    // quest's Premium gate only to the shipwreck branch.
                    let mut wreck_route = prompt.route.clone();
                    wreck_route.route.min_level = Some(TRAVEL_RULES.wreck_level);
                    wreck_route.route.premium = true;
                    let destination = &mut wreck_route.route.destination;
                    (destination.x, destination.y, destination.floor) = TRAVEL_RULES.wreck_cell;
                    let Ok(Some(current)) = self.current_quest_fence(session).await else {
                        return refusal(intent, TravelRefusal::StaleQuote);
                    };
                    if current.item_fence() != fence {
                        return refusal(intent, TravelRefusal::StaleQuote);
                    }
                    match self
                        .root
                        .quote_npc_travel(
                            self.character,
                            self.holder,
                            current,
                            wreck_route.clone(),
                            &self.premium_coordinator,
                        )
                        .await
                    {
                        Ok(Ok(_)) => prompt.route = wreck_route,
                        Ok(Err(
                            TravelRefusal::UnavailableRoute | TravelRefusal::PremiumRequired,
                        )) => {}
                        Ok(Err(cause)) => return refusal(intent, cause),
                        Err(_) => {
                            if let Ok(mut prompts) = self.host.newhaven_travel().paid_prompts.lock()
                            {
                                prompts.insert(session, prompt);
                            }
                            return npc_command::NpcTalkOutcome {
                                unknown: true,
                                ..npc_command::NpcTalkOutcome::only(NpcIntentDisposition::Rejected)
                            };
                        }
                    }
                }
            }
            prompt
        } else {
            let Some(route) = route.cloned() else {
                return ordinary;
            };
            let Ok(Some(current)) = self.current_quest_fence(session).await else {
                return ordinary;
            };
            if current.item_fence() != fence {
                return ordinary;
            }
            let (fare, _, item_offer) = match self
                .root
                .quote_npc_choices(
                    self.character,
                    self.holder,
                    current,
                    route.clone(),
                    &self.premium_coordinator,
                )
                .await
            {
                Ok(Ok(fare)) => fare,
                // Karith trades for a town he does not sail to yet: the quest line stands.
                Ok(Err(TravelRefusal::UnavailableRoute))
                    if ordinary
                        .conversation
                        .as_ref()
                        .is_some_and(|said| !said.lines.is_empty()) =>
                {
                    return ordinary;
                }
                Ok(Err(cause)) => return refusal(intent, cause),
                Err(_) => {
                    return npc_command::NpcTalkOutcome {
                        unknown: true,
                        ..npc_command::NpcTalkOutcome::only(NpcIntentDisposition::Rejected)
                    };
                }
            };
            let harlow = route.service == TRAVEL_RULES.harlow;
            let introduce_passage = harlow && text.contains(TRAVEL_RULES.introduction_route);
            let line = if route.is_transfer_platform() {
                LINES.paid_travel_transfer_check.into()
            } else if introduce_passage {
                LINES.paid_travel_vengoth.into()
            } else if harlow {
                LINES.paid_travel_return_fare.render([&fare])
            } else if route.accepts_sail_pass() && fare == 0 {
                LINES.paid_travel_sail_pass.render([&route.display_name()])
            } else {
                LINES
                    .paid_travel_passage
                    .render([&route.display_name(), &fare])
            };
            let line =
                if let Some(offer) = PaidTravelRequest::item_offer(&route).filter(|_| item_offer) {
                    offer.to_owned()
                } else {
                    route_dialogue::confirmation(&route, line)
                };
            let runtime = self.runtime.lock().await;
            if self
                .host
                .npc_conversations()
                .current_npc(self.host.chat(), &runtime, actor, session, intent)
                .as_ref()
                != Some(&context)
            {
                return ordinary;
            }
            let Ok(mut prompts) = self.host.newhaven_travel().paid_prompts.lock() else {
                return ordinary;
            };
            prompts.insert(
                session,
                Prompt {
                    npc: intent.npc_actor,
                    context,
                    fence,
                    opened: self.host.owner_now().get(),
                    route,
                    fare: if item_offer { 0 } else { fare },
                    cash_alternative: item_offer.then_some(fare),
                    introduce_passage,
                    storm_roll: None,
                    departure_confirmed: false,
                    ghostship_warning_acknowledged: false,
                },
            );
            return npc_command::NpcConversations::reply_with_state(
                intent,
                line,
                NpcConversationState::Confirming,
            );
        };
        #[cfg(any(test, feature = "test-support"))]
        if let Ok(barrier) = super::PAID_CONFIRMATION_FENCE.try_with(std::sync::Arc::clone) {
            barrier.0.notify_one();
            barrier.1.notified().await;
        }
        // A busy holder at the confirmation fence keeps the quote for a retry
        // instead of refusing a still-current paid passage.
        let budget = super::super::npc_command::host::AdmissionRetryBudget::for_command(self.root);
        let current = match budget
            .retry_command_guard(async || self.current_quest_fence_durable(session).await)
            .await
        {
            Ok(Some(current)) if current.item_fence() == prompt.fence => current,
            Ok(_) | Err(crate::durability::DurabilityError::CommitRejected) => {
                return refusal(intent, TravelRefusal::StaleQuote);
            }
            Err(error)
                if error.is_holder_unavailable()
                    || matches!(
                        error,
                        crate::durability::DurabilityError::RootPassDeadlineExceeded
                    ) =>
            {
                return self.retry_paid_confirmation(session, prompt, intent);
            }
            Err(error) => {
                return npc_command::NpcReadRefusal::Durability(error).reply(
                    intent,
                    command,
                    "paid_travel_fence",
                );
            }
        };
        drop(budget);
        if let Err(reason) = self
            .select_landing(command, current, &mut prompt, routes)
            .await
        {
            return refusal(intent, reason);
        }
        let request = match self
            .paid_travel_request(actor, command, intent, &prompt, current.character_id)
            .await
        {
            Ok(request) => request,
            Err(npc_command::NpcReadRefusal::Durability(error))
                if error.is_holder_unavailable()
                    || matches!(
                        error,
                        crate::durability::DurabilityError::RootPassDeadlineExceeded
                    ) =>
            {
                return self.retry_paid_confirmation(session, prompt, intent);
            }
            Err(_) => return refusal(intent, TravelRefusal::UnavailableRoute),
        };
        let frozen = FrozenTravel {
            command: request.command,
            npc: context.2,
            route: request.route.route.key.clone(),
            fare: prompt.fare,
            arrival: request.arrival,
        };
        {
            let (mut runtime, states) =
                super::lock_runtime_and_spell_states(&self.runtime, self.host.spell_states()).await;
            if self.host.npc_conversations().current_npc(
                self.host.chat(),
                &runtime,
                actor,
                session,
                intent,
            ) != Some(prompt.context)
            {
                return refusal(intent, TravelRefusal::StaleQuote);
            }
            if states.is_dead(actor) || states.has_pending_spell_commit(actor, session) {
                return ordinary;
            }
            let Ok(position) = runtime.read_actor_position(actor) else {
                return ordinary;
            };
            let capture = TravelCapture {
                session: fence,
                content: position.context(),
                position_revision: position.revision(),
            };
            let Ok(work) = runtime.issue_owner_work() else {
                return ordinary;
            };
            let Ok(owner) = runtime.owner_fence() else {
                return ordinary;
            };
            let mut slot = TravelHoldSlot::default();
            if slot
                .start(
                    frozen.clone(),
                    capture.clone(),
                    work,
                    owner,
                    std::time::Instant::now(),
                )
                .is_err()
            {
                return ordinary;
            }
            let Ok(mut holds) = self.host.newhaven_travel().holds.lock() else {
                return ordinary;
            };
            holds.insert(
                session,
                Invocation {
                    actor,
                    npc: intent.npc_actor,
                    capture,
                    frozen,
                    route: Departure::Paid(Box::new(request)),
                    slot,
                    committed: false,
                    placed: None,
                },
            );
        }
        match self.host.reconcile_newhaven_travel(actor, session).await {
            Some(TravelOutcome::Completed) => {
                let mut result = npc_command::NpcConversations::bank_reply(
                    intent,
                    departure_line(&prompt.route).into(),
                );
                result.inventory_changed = prompt.fare > 0
                    || prompt.route.accepts_sail_pass()
                    || prompt.cash_alternative.is_some();
                if let Some(conversation) = result.conversation.as_mut() {
                    conversation.open = None;
                }
                result
            }
            Some(TravelOutcome::Refused(cause)) => refusal(intent, cause),
            None => npc_command::NpcTalkOutcome {
                unknown: true,
                ..npc_command::NpcTalkOutcome::only(NpcIntentDisposition::Rejected)
            },
        }
    }

    fn retry_paid_confirmation(
        &self,
        session: crate::foundation::GameSessionId,
        prompt: Prompt,
        intent: &NpcTalkIntent,
    ) -> npc_command::NpcTalkOutcome {
        let mut reply = npc_command::NpcConversations::reply_with_state(
            intent,
            "I cannot check your request right now. Please try again.".into(),
            NpcConversationState::Confirming,
        );
        reply.disposition = NpcIntentDisposition::RateLimited;
        if let Ok(mut prompts) = self.host.newhaven_travel().paid_prompts.lock() {
            prompts.entry(session).or_insert(prompt);
        }
        reply
    }

    async fn paid_travel_request(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        intent: &NpcTalkIntent,
        prompt: &Prompt,
        character_id: crate::domain::CharacterId,
    ) -> Result<PaidTravelRequest, npc_command::NpcReadRefusal> {
        use crate::durability::item_transfer::ItemTransferError;
        use npc_command::NpcReadRefusal::{Durability, Unavailable};
        let derive = |slot: u8| {
            super::super::npc_trade_command::derived(
                format!("oteryn:npc-travel:v1:{slot}").as_bytes(),
                command.game_session_id,
                command.command_id,
            )
        };
        let occurrence = TravelOccurrence::from_bytes(derive(0)).map_err(|_| Unavailable)?;
        let mut route = prompt.route.clone();
        if PASSAGE.as_ref().is_ok_and(|rule| rule.applies(&route)) {
            route = self
                .root
                .preview_detour(character_id, occurrence.as_bytes(), route)
                .await
                .map_err(Durability)?;
        }
        #[cfg(not(any(test, feature = "test-support")))]
        let haunted = PaidTravelRequest::is_haunted_darashia(&prompt.route);
        #[cfg(not(any(test, feature = "test-support")))]
        let diversion = haunted
            && self
                .root
                .haunted_travel_diversion(character_id, occurrence.as_bytes())
                .await
                .map_err(Durability)?;
        let runtime = self.runtime.lock().await;
        self.host
            .npc_conversations()
            .current_npc(
                self.host.chat(),
                &runtime,
                actor,
                command.game_session_id,
                intent,
            )
            .ok_or(Unavailable)?;
        let authored = &route.route.destination;
        let mut destination = crate::durability::character_last_position::LastPositionCell {
            x: authored.x,
            y: authored.y,
            floor: authored.floor,
        };
        if PaidTravelRequest::is_haunted_darashia(&prompt.route) {
            #[cfg(any(test, feature = "test-support"))]
            let diversion = ghostship::diverts_to_ghostship(
                runtime.content_pin().server_artifact_digest(),
                occurrence,
            )
            .ok_or(Unavailable)?;
            if diversion {
                destination = PaidTravelRequest::GHOSTSHIP_DESTINATION;
            }
        }
        let cell = crate::foundation::MovementLocalPosition {
            x: destination.x,
            y: destination.y,
            floor: destination.floor,
        };
        if !super::super::npc_command::host::respawn_cell_admissible(
            self.host.movement_cells().index(),
            self.host.movement_cells().scope(),
            self.world_id,
            runtime.content_pin().server_artifact_digest(),
            &std::collections::BTreeSet::new(),
            cell,
        ) || self.host.bundle_map().is_some_and(|map| {
            crate::content::bundle_spell_tiles::tile_pos(crate::content::LogicalCell {
                x: cell.x,
                y: cell.y,
                z: i32::from(cell.floor),
            })
            .is_none_or(|tile| map.facts.house_tile(tile) || map.facts.doors().blocks(tile))
        }) {
            return Err(Unavailable);
        }
        let (gold, platinum, crystal) =
            npc_command::bank_coin_definitions(self, &runtime).ok_or(Unavailable)?;
        let index = super::super::npc_command::host::pinned_index(&runtime, self.active_generation)
            .ok_or(Unavailable)?;
        let backpack = crate::durability::item_mint::TypedDefinitionRef {
            family: "Item".into(),
            production_key: crate::gameplay_transport::npc_command::DEFAULT_BACKPACK.into(),
            revision_ref: index
                .revision(crate::gameplay_transport::npc_command::DEFAULT_BACKPACK)
                .ok_or(Unavailable)?
                .into(),
        };
        drop(runtime);
        let native = self
            .active_generation
            .and_then(|generation| generation.native_gameplay())
            .ok_or(Unavailable)?;
        #[cfg(any(test, feature = "test-support"))]
        if let Ok(barrier) = super::PAID_CONFIRMATION_BACKPACK.try_with(std::sync::Arc::clone) {
            barrier.0.notify_one();
            barrier.1.notified().await;
        }
        let stored = self
            .root
            .read_character_backpack(self.character, character_id)
            .await
            .map_err(|error| match error {
                ItemTransferError::Unavailable(error) => Durability(error),
                _ => Unavailable,
            })?;
        let backpack = super::super::npc_command::host::generation_item_facts(
            native,
            stored
                .as_ref()
                .map(|stored| &stored.backpack.definition)
                .unwrap_or(&backpack),
        )
        .map_err(|_| Unavailable)?;
        Ok(PaidTravelRequest {
            command: crate::foundation::CommandRef::new(
                command.game_session_id,
                crate::foundation::CommandId::new(command.command_id).map_err(|_| Unavailable)?,
            ),
            arrival: PendingArrival {
                occurrence,
                world_id: self.world_id,
                destination,
            },
            route,
            postman_catalogue: self.quest_catalogue.clone(),
            sail_pass_content_digest: (prompt.route.accepts_sail_pass()
                || prompt.cash_alternative.is_some())
            .then(|| native.source_digest()),
            fee: FeeBurnRequest {
                cause: FeeBurnCause::NpcTravel {
                    service: prompt.route.service.clone(),
                    occurrence: occurrence.as_bytes(),
                },
                fee_gold_units: prompt.fare,
                transaction_id: derive(1),
                event_id: derive(2),
                occurred_at_unix_ms: super::super::npc_trade_command::unix_ms_now(),
                server_build_id: crate::durability::character_authority::SERVER_BUILD_ID.into(),
                change: FeeChangeFacts {
                    item_instance_ids: [derive(3), derive(4)],
                    gold,
                    platinum,
                    crystal,
                    backpack,
                },
            },
        })
    }
}
