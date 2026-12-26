//! NPC departures share one travel hold and arrival owner, including free Newhaven routes.
use super::npc_command::host::{
    AdmissionRetryBudget, NpcHost, NpcOwner, SecureIdentifiers, UseCommand,
    lock_runtime_and_spell_states,
};
use super::npc_travel::{FrozenTravel, TravelCapture, TravelHoldSlot};
use super::{npc_command, npc_trade_command};
use crate::content::newhaven_travel::NewhavenRoute;
use crate::durability::character_last_position::FinalLastPosition;
use crate::durability::npc_travel::{PendingArrival, TravelOccurrence, TravelRefusal};
use crate::foundation::{ExactActorRef, GameSessionId};
use oteryn_gameplay_npc::travel_prompt::{TravelConfirmation, TravelPrompt};
use oteryn_protocol_oteryn::npc_service::{NpcIntentDisposition, NpcTalkIntent};
use oteryn_protocol_oteryn::world_spatial_entities::EntityRef;
use std::collections::HashMap;

#[cfg(any(test, feature = "test-support"))]
tokio::task_local! {
    pub static PAID_CONFIRMATION_FENCE: std::sync::Arc<(tokio::sync::Notify, tokio::sync::Notify)>;
}

type Prompt = TravelPrompt<NewhavenRoute, (EntityRef, u64, u64)>;

#[derive(Clone)]
pub enum Departure {
    Tutorial(NewhavenRoute),
    Quest(Box<super::npc_command::catalogue::teleport::DepartureProof>),
    Paid(Box<crate::durability::npc_travel::PaidTravelRequest>),
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum TravelOutcome {
    Completed,
    Refused(TravelRefusal),
}

pub struct Invocation {
    pub actor: ExactActorRef,
    pub npc: EntityRef,
    pub capture: TravelCapture,
    pub frozen: FrozenTravel,
    pub route: Departure,
    pub slot: TravelHoldSlot,
    pub committed: bool,
    pub placed: Option<FinalLastPosition>,
}

#[derive(Default)]
pub struct NewhavenTravel {
    prompts: std::sync::Mutex<HashMap<GameSessionId, Prompt>>,
    paid_prompts: std::sync::Mutex<HashMap<GameSessionId, paid::Prompt>>,
    pub holds: std::sync::Mutex<HashMap<GameSessionId, Invocation>>,
    #[cfg(any(test, feature = "test-support"))]
    jack_fate_test_roll: std::sync::Mutex<Option<bool>>,
}

#[path = "paid_travel.rs"]
mod paid;

impl NewhavenTravel {
    fn roll_jack_fate_storm(&self) -> Option<bool> {
        #[cfg(any(test, feature = "test-support"))]
        if let Some(roll) = self.jack_fate_test_roll.lock().ok()?.take() {
            return Some(roll);
        }
        SecureIdentifiers::random::<1>().map(|sample| sample[0] & 7 == 0)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_jack_fate_test_roll(&self, roll: bool) -> bool {
        self.jack_fate_test_roll.lock().is_ok_and(|mut slot| {
            *slot = Some(roll);
            true
        })
    }

    pub fn held(&self, session: GameSessionId) -> bool {
        self.holds.lock().map_or(true, |holds| {
            holds.get(&session).is_some_and(|held| held.slot.is_held())
        })
    }
    pub fn forget(&self, session: GameSessionId) {
        if let Ok(mut prompts) = self.paid_prompts.lock() {
            prompts.remove(&session);
        }
        if let Ok(mut prompts) = self.prompts.lock() {
            prompts.remove(&session);
        }
        if let Ok(mut holds) = self.holds.lock() {
            holds.remove(&session);
        }
    }
    pub fn death(&self, session: GameSessionId) {
        if let Ok(mut holds) = self.holds.lock()
            && let Some(held) = holds.get_mut(&session)
        {
            held.slot.cancel_for_death();
        }
    }
}

impl<H: NpcHost> NpcOwner<'_, '_, '_, '_, H> {
    pub async fn newhaven_talk(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        intent: NpcTalkIntent,
    ) -> npc_command::NpcTalkOutcome {
        use npc_command::NpcConversations;
        let session = command.game_session_id;
        if self.host.newhaven_travel().held(session) {
            let quest = self
                .host
                .newhaven_travel()
                .holds
                .lock()
                .ok()
                .and_then(|h| {
                    h.get(&session)
                        .map(|h| matches!(h.route, Departure::Quest(_)))
                })
                .unwrap_or(false);
            if quest {
                return npc_command::catalogue::resume(self, command, None)
                    .await
                    .unwrap_or_else(|| npc_command::NpcTalkOutcome {
                        unknown: true,
                        ..npc_command::NpcTalkOutcome::only(NpcIntentDisposition::Rejected)
                    });
            }
            let paid = self
                .host
                .newhaven_travel()
                .holds
                .lock()
                .ok()
                .and_then(|holds| {
                    holds.get(&session).map(|held| {
                        held.frozen.fare > 0 || matches!(&held.route, Departure::Paid(request) if request.route.accepts_sail_pass())
                    })
                })
                .unwrap_or(false);
            let known = self.host.reconcile_newhaven_travel(actor, session).await;
            return npc_command::NpcTalkOutcome {
                unknown: known.is_none(),
                inventory_changed: paid && known == Some(TravelOutcome::Completed),
                ..npc_command::NpcTalkOutcome::only(NpcIntentDisposition::Rejected)
            };
        }
        let received_at = self.host.owner_now();
        let ordinary =
            npc_command::npc_bank_talk(self, actor, command, intent.clone(), received_at).await;
        let ordinary = self
            .paid_travel_talk(actor, command, &intent, ordinary, received_at)
            .await;
        if ordinary.disposition != NpcIntentDisposition::Ok
            || ordinary.inventory_changed
            || ordinary.unknown
        {
            return ordinary;
        }
        let tutorial_enabled = self.host.tutorial_enabled().await;
        let (route, conversation, catalogue, capture, work, npc_key) = {
            let (mut runtime, spells) = self.host.runtime_with_spell_states().await;
            if spells.is_dead(actor) {
                return ordinary;
            }
            let Some(npc) = self.host.chat().engaged(session) else {
                return ordinary;
            };
            if npc.placement_identity() != intent.npc_actor.identity {
                return ordinary;
            }
            let Some(key) = runtime.npc_key(npc).map(str::to_owned) else {
                return ordinary;
            };
            let Some(route) = NewhavenRoute::for_npc(&key) else {
                return ordinary;
            };
            let Some(conversation) = self.host.chat().npc_conversation_generation(session) else {
                return ordinary;
            };
            let Some(book) = self.host.chat().npc_talk() else {
                return ordinary;
            };
            let Ok(position) = runtime.read_actor_position(actor) else {
                return ordinary;
            };
            if route == NewhavenRoute::Seagull
                && (!tutorial_enabled || !self.host.tutorial_cell(position.position()))
            {
                return ordinary;
            }
            let Some(fence) = command.item_fence else {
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
            (
                route,
                conversation,
                book.catalogue_revision(),
                capture,
                work,
                key,
            )
        };
        // Anna's topic lives with NPC focus; Crystal has no separate passage deadline.
        let now = if route == NewhavenRoute::Anna {
            0
        } else {
            self.host.owner_now().get() / 1000
        };
        let text = intent.text.trim().to_ascii_lowercase();
        // Crystal 201189f8 anna.lua:82-95; no quest/storage prerequisite.
        // Read the durable level; the commit owner independently checks it again.
        let anna = route == NewhavenRoute::Anna;
        let contains = |word: &str| {
            text.split(|c: char| !c.is_alphanumeric())
                .any(|token| token == word)
        };
        let passage = if anna {
            contains("passage")
        } else {
            text == "rookgaard"
        };
        let yes = if anna {
            contains("yes")
        } else {
            text == "yes" || text == "sure"
        };
        let under_level = if anna && (passage || yes) {
            use npc_command::{NpcReadRefusal, read_npc_progression, read_npc_quest_fence};
            let budget = AdmissionRetryBudget::for_command(self.root);
            let fence = match read_npc_quest_fence(self, command, &budget).await {
                Ok(fence) if fence.item_fence() == capture.session => fence,
                Ok(_) => return NpcReadRefusal::Stale.reply(&intent, command, "anna_travel_fence"),
                Err(error) => return error.reply(&intent, command, "anna_travel_fence"),
            };
            let progress = match read_npc_progression(self, fence.character_id, &budget).await {
                Ok(progress) => progress,
                Err(error) => return error.reply(&intent, command, "anna_travel_level"),
            };
            progress.level < route.min_level()
        } else {
            false
        };
        let (runtime, spells) = self.host.runtime_with_spell_states().await;
        if capture.session.game_session_id != session
            || spells.is_dead(actor)
            || !super::npc_command::host::current_item_actor(
                &runtime,
                &spells,
                actor,
                capture.session,
            )
            || !runtime.read_actor_position(actor).is_ok_and(|position| {
                position.context() == capture.content
                    && position.revision() == capture.position_revision
            })
            || self
                .host
                .npc_conversations()
                .current_npc(self.host.chat(), &runtime, actor, session, &intent)
                .is_none_or(|context| {
                    context.0 != catalogue || context.1 != conversation || context.2 != npc_key
                })
        {
            return ordinary;
        }
        if under_level {
            if yes
                && !passage
                && let Ok(mut prompts) = self.host.newhaven_travel().prompts.lock()
            {
                prompts.remove(&session);
            }
            return NpcConversations::bank_reply(
                &intent,
                if passage {
                    "You need to be at least level 8 to travel to Targuna. Keep training!"
                } else {
                    "You need to be at least level 8 to travel."
                }
                .into(),
            );
        }
        let prompt = {
            let Ok(mut prompts) = self.host.newhaven_travel().prompts.lock() else {
                return ordinary;
            };
            if text == "bye"
                || (anna && !passage && !yes && contains("no"))
                || (!anna && text == "no")
            {
                let cancelled = prompts.remove(&session).is_some_and(|prompt| {
                    prompt.is_current(&(intent.npc_actor, conversation, catalogue), now)
                });
                if anna && cancelled && text != "bye" {
                    return NpcConversations::bank_reply(
                        &intent,
                        "No problem. Come back when you're ready to explore Targuna!".into(),
                    );
                }
                return ordinary;
            }
            if passage {
                prompts.insert(
                    session,
                    Prompt::new(
                        route,
                        (intent.npc_actor, conversation, catalogue),
                        now,
                        route == NewhavenRoute::Seagull,
                    ),
                );
                return NpcConversations::bank_reply(
                    &intent,
                    if anna {
                        "I'm offering a ferry service to the island {Targuna}, are you interested?"
                            .into()
                    } else {
                        format!(
                            "Do you want a free passage to {}?",
                            route.key().replace('_', " ")
                        )
                    },
                );
            }
            let Some(prompt) = prompts.get_mut(&session) else {
                return ordinary;
            };
            let context = (intent.npc_actor, conversation, catalogue);
            if !prompt.is_current(&context, now) {
                prompts.remove(&session);
                return ordinary;
            }
            if !yes {
                return ordinary;
            }
            match prompt.confirm(&context, now) {
                TravelConfirmation::RepeatConfirmation => {
                    return NpcConversations::bank_reply(
                        &intent,
                        "This passage is one way. Are you sure?".into(),
                    );
                }
                TravelConfirmation::Ready(selected) => {
                    prompts.remove(&session);
                    Some(selected)
                }
                TravelConfirmation::Refused => {
                    prompts.remove(&session);
                    None
                }
            }
        };
        let Some(route) = prompt else {
            return ordinary;
        };
        let Ok(command_id) = crate::foundation::CommandId::new(command.command_id) else {
            return ordinary;
        };
        let Ok(occurrence) = TravelOccurrence::from_bytes(npc_trade_command::derived(
            b"oteryn:newhaven-travel:v1",
            session,
            command.command_id,
        )) else {
            return ordinary;
        };
        let destination = route.destination();
        let frozen = FrozenTravel {
            command: crate::foundation::CommandRef::new(session, command_id),
            npc: npc_key,
            route: route.key().into(),
            fare: 0,
            arrival: PendingArrival {
                occurrence,
                world_id: self.world_id,
                destination: crate::durability::character_last_position::LastPositionCell {
                    x: destination.0,
                    y: destination.1,
                    floor: destination.2,
                },
            },
        };
        let mut slot = TravelHoldSlot::default();
        {
            let Ok(owner) = runtime.owner_fence() else {
                return ordinary;
            };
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
                    route: Departure::Tutorial(route),
                    slot,
                    committed: false,
                    placed: None,
                },
            );
        }
        drop(spells);
        drop(runtime);
        let known = self.host.reconcile_newhaven_travel(actor, session).await;
        match known {
            Some(TravelOutcome::Completed) => {
                let mut reply = NpcConversations::bank_reply(&intent, if anna {
                    "Very well, I'll take you to Targuna then. The locals there could use a helping hand!"
                } else { "Safe travels." }.into());
                if let Some(conversation) = reply.conversation.as_mut() {
                    conversation.open = None;
                }
                reply
            }
            Some(TravelOutcome::Refused(_)) => {
                NpcConversations::bank_reply(&intent, "You cannot take this passage yet.".into())
            }
            None => npc_command::NpcTalkOutcome {
                unknown: true,
                ..npc_command::NpcTalkOutcome::only(NpcIntentDisposition::Rejected)
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::NewhavenTravel;

    #[test]
    fn jack_fate_storm_draw_is_owner_scoped_and_consumed_once() {
        let owner = NewhavenTravel::default();
        let other = NewhavenTravel::default();
        assert!(owner.set_jack_fate_test_roll(true));
        assert!(other.set_jack_fate_test_roll(false));
        assert_eq!(owner.roll_jack_fate_storm(), Some(true));
        assert_eq!(other.roll_jack_fate_storm(), Some(false));
        assert!(
            owner
                .jack_fate_test_roll
                .lock()
                .is_ok_and(|roll| roll.is_none())
        );
        assert!(
            other
                .jack_fate_test_roll
                .lock()
                .is_ok_and(|roll| roll.is_none())
        );
    }
}
