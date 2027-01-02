//! A risky passage asks for consent before accepting a destination.
//! Both replies retain the ordinary captain, session and timeout fences.
use super::*;

pub(super) enum Step {
    Ordinary,
    Reply(npc_command::NpcTalkOutcome),
    Sail(Box<Prompt>),
}

impl<H: NpcHost> NpcOwner<'_, '_, '_, '_, H> {
    pub(super) fn detour_step(
        &self,
        command: UseCommand,
        intent: &NpcTalkIntent,
        context: &(u64, u64, String),
        routes: &[TravelRoute],
        previous: Option<&Prompt>,
        received: SemanticTimeMicros,
    ) -> Step {
        let Ok(rule) = PASSAGE.as_ref() else {
            return Step::Ordinary;
        };
        if context.2 != rule.npc {
            return Step::Ordinary;
        }
        let Some(fence) = command.item_fence else {
            return Step::Ordinary;
        };
        let text = intent.text.trim().to_ascii_lowercase();
        let session = command.game_session_id;
        let reject = || Step::Reply(refusal(intent, TravelRefusal::UnavailableRoute));
        let (prompt, lines) = if text == rule.keyword {
            let started = self.host.quest_sessions().lock().is_ok_and(|sessions| {
                sessions
                    .get(&session)
                    .and_then(|s| s.copy.as_ref())
                    .and_then(|copy| copy.tracks().get(rule.quest_gate).copied())
                    .is_some_and(|value| value >= 1)
            });
            if !started {
                return reject();
            }
            let Some(mut route) = routes
                .iter()
                .find(|r| r.service == rule.service && r.boat && !r.held)
                .cloned()
            else {
                return reject();
            };
            route.route.key = rule.keyword.into();
            route.quest_gate = Some(rule.quest_gate.into());
            route.crystal_callback = false;
            route.postman = false;
            route.ticket = None;
            route.yalahar_gate = false;
            route.yalahar_town_gate = None;
            route.partial_quest_callback = None;
            route.route.required_quest_tracks.clear();
            route.route.min_level = None;
            route.route.premium = true;
            (
                Prompt {
                    npc: intent.npc_actor,
                    context: context.clone(),
                    fence,
                    opened: received.get(),
                    route,
                    fare: 0,
                    ghostship_warning_acknowledged: false,
                    introduce_passage: false,
                    storm_roll: None,
                    departure_confirmed: false,
                    cash_alternative: None,
                },
                rule.warning.clone(),
            )
        } else if let Some(pending) = previous.filter(|p| rule.applies(&p.route)) {
            if !pending.matches_confirmation(intent.npc_actor, context, fence, received.get()) {
                return Step::Reply(refusal(intent, TravelRefusal::StaleQuote));
            }
            let mut prompt = pending.clone();
            if prompt.departure_confirmed {
                let Some(port) = rule.destinations.iter().find(|d| d.name == text) else {
                    return reject();
                };
                prompt.route.keyword = port.name.into();
                prompt.route.route.price = port.gold;
                prompt.fare = port.gold;
                return Step::Sail(Box::new(prompt));
            }
            if text != "yes" {
                return reject();
            }
            prompt.departure_confirmed = true;
            (prompt, vec![rule.question.into()])
        } else {
            return Step::Ordinary;
        };
        let Ok(mut prompts) = self.host.newhaven_travel().paid_prompts.lock() else {
            return reject();
        };
        prompts.insert(session, prompt);
        Step::Reply(npc_command::NpcTalkOutcome {
            conversation: Some(NpcConversation {
                open: Some((intent.npc_actor, NpcConversationState::Confirming)),
                lines,
            }),
            ..npc_command::NpcTalkOutcome::only(NpcIntentDisposition::Ok)
        })
    }
}
