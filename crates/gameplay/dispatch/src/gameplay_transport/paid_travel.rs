//! Ship/carpet confirmations feed the same travel hold and relocation used by Newhaven.
use super::*;
use crate::content::npc_catalogue::travel::TravelRoute;
use crate::durability::item_fee_burn::{FeeBurnCause, FeeBurnRequest, FeeChangeFacts};
use crate::durability::npc_travel::{PaidTravelRequest, TravelRefusal};
use crate::map::view::MapFacts;
use oteryn_protocol_oteryn::npc_service::{NpcConversation, NpcConversationState};
use oteryn_simulation_determinism::SemanticTimeMicros;

#[path = "paid_travel/ghostship.rs"]
mod ghostship;
#[path = "paid_travel/quest_confirmation.rs"]
mod quest_confirmation;

#[derive(Clone)]
pub(super) struct Prompt {
    npc: EntityRef,
    context: (u64, u64, String),
    fence: crate::durability::item_transfer::CurrentCharacterItemFence,
    opened: u64,
    route: TravelRoute,
    fare: u64,
    ghostship_warning_acknowledged: bool,
    introduce_passage: bool,
    storm_roll: Option<bool>,
    departure_confirmed: bool,
}

fn contains_whole_keyword(text: &str, keyword: &str) -> bool {
    text.match_indices(keyword).any(|(start, matched)| {
        !text[..start].ends_with(char::is_alphanumeric)
            && !text[start + matched.len()..].starts_with(char::is_alphanumeric)
    })
}

fn open_conversation(npc: EntityRef) -> NpcConversation {
    NpcConversation {
        open: Some((npc, NpcConversationState::Open)),
        lines: Vec::new(),
    }
}

fn departure_line(route: &TravelRoute) -> &'static str {
    if route.is_transfer_platform() {
        "Log out on the departure platform when you are ready for your world transfer."
    } else if matches!(
        route.service.as_str(),
        "oteryn:service.travel.harlow" | "oteryn:service.travel.harlow_vengoth"
    ) {
        "Okay. Enjoy."
    } else {
        "Set the sails!"
    }
}

fn refusal(intent: &NpcTalkIntent, cause: TravelRefusal) -> npc_command::NpcTalkOutcome {
    let line = match cause {
        TravelRefusal::HoneymoonIneligible => "Sorry, not possible.",
        TravelRefusal::SinbeardCheese => {
            "Scarab cheese? You smell like dragon breath! Get off my boat at once!"
        }
        TravelRefusal::UnavailableRoute => "I'm sorry but I don't sail there.",
        TravelRefusal::PremiumRequired => {
            "I'm sorry, but you need a premium account in order to travel."
        }
        TravelRefusal::ScarabCheese { carpet: true } => {
            "Ugh... What is that stench? Cough! Cough! Not scarab cheese! Get out of here!"
        }
        TravelRefusal::ScarabCheese { carpet: false } => {
            "That cheese of yours stinks! Please leave!"
        }
        TravelRefusal::CombatBlocked => {
            "First get rid of those blood stains! You are not going to ruin my vehicle!"
        }
        TravelRefusal::Exhausted => {
            "Sorry, but you need to wait three seconds before travel again."
        }
        TravelRefusal::ArrivalPending => "You cannot travel while another arrival is pending.",
        TravelRefusal::StaleQuote => {
            "The offer has expired. Please ask for your destination again."
        }
        TravelRefusal::TransferRestricted => {
            "Before you transfer, you must clear any red or black skull, give up guild leadership and close your Tibia Coin market offers."
        }
        TravelRefusal::InsufficientFunds => "You don't have enough money.",
    };
    npc_command::NpcConversations::bank_reply(intent, line.into())
}

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(in crate::gameplay_transport) async fn follow_npc_session(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        shown: Option<EntityRef>,
    ) -> Option<npc_command::NpcUpdate> {
        let runtime = self.runtime.lock().await;
        let conversations = &self.states.npc_conversations;
        let chat = &self.states.chat;
        let mut update = conversations.follow(chat, &runtime, session, shown);
        if let Ok(mut prompts) = self.states.newhaven_travel.paid_prompts.lock()
            && let Some(prompt) = prompts.get(&session)
        {
            let npc = prompt.npc;
            let intent = NpcTalkIntent {
                npc_actor: npc,
                text: String::new(),
            };
            if prompt.is_live(self.owner_now().get())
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

    pub(in crate::gameplay_transport) async fn resume_paid_travel(
        &self,
        actor: ExactActorRef,
        command: connection::UseCommand,
    ) -> Option<npc_command::NpcTalkOutcome> {
        let (fare, npc, line) = {
            let holds = self.states.newhaven_travel.holds.lock().ok()?;
            let held = holds.get(&command.game_session_id)?;
            if held.frozen.command.command_id().get() != command.command_id {
                return None;
            }
            let Departure::Paid(request) = &held.route else {
                return None;
            };
            (held.frozen.fare, held.npc, departure_line(&request.route))
        };
        let result = self
            .reconcile_newhaven_travel(actor, command.game_session_id)
            .await;
        let intent = NpcTalkIntent {
            npc_actor: npc,
            text: String::new(),
        };
        Some(match result {
            Some(true) => {
                let mut outcome = npc_command::NpcConversations::bank_reply(&intent, line.into());
                outcome.inventory_changed = fare > 0;
                if let Some(conversation) = outcome.conversation.as_mut() {
                    conversation.open = None;
                }
                outcome
            }
            Some(false) => {
                let cause = self
                    .states
                    .newhaven_travel
                    .holds
                    .lock()
                    .ok()
                    .and_then(|mut holds| holds.remove(&command.game_session_id))
                    .and_then(|held| held.refusal)
                    .unwrap_or(TravelRefusal::UnavailableRoute);
                refusal(&intent, cause)
            }
            None => npc_command::NpcTalkOutcome {
                unknown: true,
                ..npc_command::NpcTalkOutcome::only(NpcIntentDisposition::Rejected)
            },
        })
    }
    pub(in crate::gameplay_transport) fn has_pending_paid_decline(
        &self,
        command: connection::UseCommand,
        intent: &NpcTalkIntent,
        context: &(u64, u64, String),
        received_at: SemanticTimeMicros,
    ) -> bool {
        let text = intent.text.to_ascii_lowercase();
        let Some(fence) = command.item_fence else {
            return false;
        };
        let Some(entry) = self
            .states
            .chat
            .npc_talk()
            .and_then(|book| book.get(&context.2))
        else {
            return false;
        };
        self.states
            .newhaven_travel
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
        command: connection::UseCommand,
        intent: &NpcTalkIntent,
        mut ordinary: npc_command::NpcTalkOutcome,
        received_at: SemanticTimeMicros,
    ) -> npc_command::NpcTalkOutcome {
        let session = command.game_session_id;
        let text = intent.text.trim().to_ascii_lowercase();

        let dead = ordinary.disposition == NpcIntentDisposition::Ok
            && !ordinary.unknown
            && self.states.spell_states.lock().await.is_dead(actor);
        let (context, routes, fence, previous, source_confirmation) = {
            let runtime = self.runtime.lock().await;
            let previous = match self.states.newhaven_travel.paid_prompts.lock() {
                Ok(mut prompts) => prompts.remove(&session),
                Err(_) => return ordinary,
            };
            let conversations = &self.states.npc_conversations;
            let chat = &self.states.chat;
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
                || (context.2 == "oteryn:npc.rascalio"
                    && npc_command::service_context::live_npc(
                        &runtime,
                        actor,
                        session,
                        intent.npc_actor,
                    )
                    .is_none_or(|npc| {
                        (npc.position.x, npc.position.y, npc.position.floor) != (32259, 31643, 7)
                    }))
            {
                return ordinary;
            }
            let Some(fence) = command.item_fence else {
                return ordinary;
            };
            if let Some(prompt) = &previous
                && prompt.introduce_passage
                && text.contains("no")
                && prompt.matches_confirmation(intent.npc_actor, &context, fence, received_at.get())
            {
                return npc_command::NpcConversations::reply_with_state(
                    intent,
                    "Oh well.".into(),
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
                    && !self.states.chat.engaged(session).is_some_and(|npc| {
                        npc.placement_identity() == intent.npc_actor.identity
                            && npc.actor_local_generation() == intent.npc_actor.generation
                            && self.states.chat.end_engagement(session, npc)
                    })
                {
                    return ordinary;
                }
                if decline.reset_topic {
                    npc_command::catalogue::reset_travel_topic(
                        &self.states.npc_conversations,
                        session,
                        &context,
                    );
                }
                let name = self.states.chat.speaker_name(session).unwrap_or_default();
                let window = if ungreet {
                    self.states.npc_conversations.close_window(session, None)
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
            if context.2 == "oteryn:npc.captain_waverider" {
                routes.retain(|route| {
                    let cell = match route.route.key.as_str() {
                        "travora" => (32346, 32859, -7),
                        "travora_treasure_hunt_island" => (32043, 32931, -7),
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
        let remembered = if context.2 == "oteryn:npc.captain_tiberius"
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
        let route = routes.into_iter().find(|route| {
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
        let prompt = if text == "yes"
            || source_confirmation
            || (route.is_none() && callback_confirmation)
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
                let Ok(mut prompts) = self.states.newhaven_travel.paid_prompts.lock() else {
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
                prompt.opened = self.owner_now().get();
                let Ok(mut prompts) = self.states.newhaven_travel.paid_prompts.lock() else {
                    return ordinary;
                };
                prompts.insert(session, prompt);
                return npc_command::NpcConversations::reply_with_state(
                    intent,
                    "So, it's time for the big question: DO YOU REALLY WANT TO LEAVE THIS WORLD?"
                        .into(),
                    NpcConversationState::Confirming,
                );
            }
            if prompt.introduce_passage {
                prompt.introduce_passage = false;
                prompt.opened = received_at.get();
                let line = format!(
                    "I could do that, it's not far from here. I don't run a charity organisation, though. Tell you what. Give me {} gold pieces, and me and my boat are yours for the trip. Okay?",
                    prompt.fare
                );
                let Ok(mut prompts) = self.states.newhaven_travel.paid_prompts.lock() else {
                    return ordinary;
                };
                prompts.insert(session, prompt);
                return npc_command::NpcConversations::reply_with_state(
                    intent,
                    line,
                    NpcConversationState::Confirming,
                );
            }
            if prompt.route.service == "oteryn:service.travel.jack_fate"
                && prompt.route.route.key == "thais"
            {
                // Crystal 201189f8, npc/jack_fate.lua:86–99. The warning and the
                // second confirmation are part of the same fenced conversation.
                let Some(storm) = prompt.storm_roll else {
                    let Some(roll) = self.states.newhaven_travel.roll_jack_fate_storm() else {
                        return refusal(intent, TravelRefusal::UnavailableRoute);
                    };
                    prompt.storm_roll = Some(roll);
                    let Ok(mut prompts) = self.states.newhaven_travel.paid_prompts.lock() else {
                        return ordinary;
                    };
                    prompts.insert(session, prompt);
                    return npc_command::NpcConversations::reply_with_state(
                        intent,
                        "A tropical storm may wreck the ship. Do you still want to sail?".into(),
                        NpcConversationState::Confirming,
                    );
                };
                // The pending travel request seals the selected arrival for reconciliation.
                if storm && self.session_premium_gate(session).await.premium_current() {
                    // Tibia's Goroma passage starts at level 20. Apply the
                    // quest's Premium gate only to the shipwreck branch.
                    let mut wreck_route = prompt.route.clone();
                    wreck_route.route.min_level = Some(20);
                    wreck_route.route.premium = true;
                    let destination = &mut wreck_route.route.destination;
                    (destination.x, destination.y, destination.floor) = (32161, 32558, 6);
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
                            if let Ok(mut prompts) = self.states.newhaven_travel.paid_prompts.lock()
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
            let Some(route) = route else {
                return ordinary;
            };
            let Ok(Some(current)) = self.current_quest_fence(session).await else {
                return ordinary;
            };
            if current.item_fence() != fence {
                return ordinary;
            }
            let fare = match self
                .root
                .quote_npc_travel(
                    self.character,
                    self.holder,
                    current,
                    route.clone(),
                    &self.premium_coordinator,
                )
                .await
            {
                Ok(Ok(fare)) => fare,
                Ok(Err(cause)) => return refusal(intent, cause),
                Err(_) => {
                    return npc_command::NpcTalkOutcome {
                        unknown: true,
                        ..npc_command::NpcTalkOutcome::only(NpcIntentDisposition::Rejected)
                    };
                }
            };
            let harlow = route.service == "oteryn:service.travel.harlow";
            let introduce_passage = harlow && text.contains("vengoth");
            let line = if route.is_transfer_platform() {
                "You meet all in-game requirements for a character world transfer. Have you also paid in the Store and set the character and world in your account on the Tibia website?".into()
            } else if introduce_passage {
                "So you are saying you're looking for someone to take you to Vengoth?".into()
            } else if harlow {
                format!("Want me to bring you to Vengoth again for {fare} gold?")
            } else if route.accepts_sail_pass() && fare == 0 {
                format!(
                    "Your Sail Pass will cover the trip to {}. Do you wish to set sail?",
                    route.display_name()
                )
            } else {
                format!(
                    "Do you seek a passage to {} for {fare} gold?",
                    route.display_name()
                )
            };
            let runtime = self.runtime.lock().await;
            if self
                .states
                .npc_conversations
                .current_npc(&self.states.chat, &runtime, actor, session, intent)
                .as_ref()
                != Some(&context)
            {
                return ordinary;
            }
            let Ok(mut prompts) = self.states.newhaven_travel.paid_prompts.lock() else {
                return ordinary;
            };
            prompts.insert(
                session,
                Prompt {
                    npc: intent.npc_actor,
                    context,
                    fence,
                    opened: self.owner_now().get(),
                    route,
                    fare,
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
        #[cfg(test)]
        if let Ok(barrier) = super::PAID_CONFIRMATION_FENCE.try_with(std::sync::Arc::clone) {
            barrier.0.notify_one();
            barrier.1.notified().await;
        }
        // A busy holder at the confirmation fence keeps the quote for a retry
        // instead of refusing a still-current paid passage.
        let budget = crate::gameplay_transport::AdmissionRetryBudget::for_command(self.root);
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
                let mut reply = npc_command::NpcConversations::reply_with_state(
                    intent,
                    "I cannot check your request right now. Please try again.".into(),
                    NpcConversationState::Confirming,
                );
                reply.disposition = NpcIntentDisposition::RateLimited;
                if let Ok(mut prompts) = self.states.newhaven_travel.paid_prompts.lock() {
                    prompts.insert(session, prompt);
                }
                return reply;
            }
            Err(_) => return npc_command::NpcTalkOutcome::only(NpcIntentDisposition::Rejected),
        };
        drop(budget);
        let Some(request) = self
            .paid_travel_request(actor, command, intent, &prompt, current.character_id)
            .await
        else {
            return refusal(intent, TravelRefusal::UnavailableRoute);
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
                super::lock_runtime_and_spell_states(&self.runtime, &self.states.spell_states)
                    .await;
            if self.states.npc_conversations.current_npc(
                &self.states.chat,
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
            let Ok(mut holds) = self.states.newhaven_travel.holds.lock() else {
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
                    refusal: None,
                    committed: false,
                    placed: None,
                },
            );
        }
        match self.reconcile_newhaven_travel(actor, session).await {
            Some(true) => {
                let mut result = npc_command::NpcConversations::bank_reply(
                    intent,
                    departure_line(&prompt.route).into(),
                );
                result.inventory_changed = prompt.fare > 0 || prompt.route.accepts_sail_pass();
                if let Some(conversation) = result.conversation.as_mut() {
                    conversation.open = None;
                }
                result
            }
            Some(false) => {
                let cause = self
                    .states
                    .newhaven_travel
                    .holds
                    .lock()
                    .ok()
                    .and_then(|mut holds| holds.remove(&session))
                    .and_then(|held| held.refusal)
                    .unwrap_or(TravelRefusal::UnavailableRoute);
                refusal(intent, cause)
            }
            None => npc_command::NpcTalkOutcome {
                unknown: true,
                ..npc_command::NpcTalkOutcome::only(NpcIntentDisposition::Rejected)
            },
        }
    }

    async fn paid_travel_request(
        &self,
        actor: ExactActorRef,
        command: connection::UseCommand,
        intent: &NpcTalkIntent,
        prompt: &Prompt,
        character_id: crate::domain::CharacterId,
    ) -> Option<PaidTravelRequest> {
        let derive = |slot: u8| {
            super::super::npc_trade_command::derived(
                format!("oteryn:npc-travel:v1:{slot}").as_bytes(),
                command.game_session_id,
                command.command_id,
            )
        };
        let occurrence = TravelOccurrence::from_bytes(derive(0)).ok()?;
        #[cfg(not(test))]
        let haunted = PaidTravelRequest::is_haunted_darashia(&prompt.route);
        #[cfg(not(test))]
        let diversion = haunted
            && self
                .root
                .haunted_travel_diversion(character_id, occurrence.as_bytes())
                .await
                .ok()?;
        let runtime = self.runtime.lock().await;
        self.states.npc_conversations.current_npc(
            &self.states.chat,
            &runtime,
            actor,
            command.game_session_id,
            intent,
        )?;
        let authored = &prompt.route.route.destination;
        let mut destination = crate::durability::character_last_position::LastPositionCell {
            x: authored.x,
            y: authored.y,
            floor: authored.floor,
        };
        if PaidTravelRequest::is_haunted_darashia(&prompt.route) {
            #[cfg(test)]
            let diversion = ghostship::diverts_to_ghostship(
                runtime.content_pin().server_artifact_digest(),
                occurrence,
            )?;
            if diversion {
                destination = PaidTravelRequest::GHOSTSHIP_DESTINATION;
            }
        }
        let cell = crate::foundation::MovementLocalPosition {
            x: destination.x,
            y: destination.y,
            floor: destination.floor,
        };
        if !super::super::respawn_cell_admissible(
            self.movement_cells().index(),
            self.movement_cells().scope(),
            self.world_id,
            runtime.content_pin().server_artifact_digest(),
            &std::collections::BTreeSet::new(),
            cell,
        ) || self.bundle_map().is_some_and(|map| {
            crate::content::bundle_spell_tiles::tile_pos(crate::content::LogicalCell {
                x: cell.x,
                y: cell.y,
                z: i32::from(cell.floor),
            })
            .is_none_or(|tile| map.facts.house_tile(tile) || map.facts.doors().blocks(tile))
        }) {
            return None;
        }
        let (gold, platinum, crystal) = npc_command::bank_coin_definitions(self, &runtime)?;
        let index =
            super::super::item_ref_admission::pinned_index(&runtime, self.active_generation)?;
        let backpack = crate::durability::item_mint::TypedDefinitionRef {
            family: "Item".into(),
            production_key: "oteryn:item.tibia.i2854".into(),
            revision_ref: index.revision("oteryn:item.tibia.i2854")?.into(),
        };
        drop(runtime);
        let native = self.active_generation?.native_gameplay()?;
        let stored = self
            .root
            .read_character_backpack(self.character, character_id)
            .await
            .ok()?;
        let backpack = super::super::item_ref_admission::generation_item_facts(
            native,
            stored
                .as_ref()
                .map(|stored| &stored.backpack.definition)
                .unwrap_or(&backpack),
        )
        .ok()?;
        Some(PaidTravelRequest {
            command: crate::foundation::CommandRef::new(
                command.game_session_id,
                crate::foundation::CommandId::new(command.command_id).ok()?,
            ),
            arrival: PendingArrival {
                occurrence,
                world_id: self.world_id,
                destination,
            },
            route: prompt.route.clone(),
            postman_catalogue: self.quest_catalogue.clone(),
            sail_pass_content_digest: prompt
                .route
                .accepts_sail_pass()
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
                server_build_id: "oteryn-game-server".into(),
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
