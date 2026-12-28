//! The public rooms of the chat.

use crate::chat::relay::RelayDestination;
use crate::chat::{ChatPosition, ChatText, SpeechMode, YellGate, local_line, local_listeners};
use crate::domain::character_name::CharacterName;
use crate::domain::premium::PremiumGate;
use crate::durability::character_authority::CharacterAuthorityError;
use crate::foundation::{ChannelRuntimeV1, ExactActorRef, GameSessionId};
use crate::gameplay_transport::host::{SocialHost, SocialOwner};
use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::ChannelSpellStates;
use oteryn_gameplay_dispatch_core::gameplay_transport::chat_intent::{
    ChatRuntime, ChatSession, PendingLocalGreeting, crowded, deliver_npc_lines,
    positioned_listeners, refusal, result, speech_mode,
};
use oteryn_gameplay_dispatch_core::gameplay_transport::npc_talk::{
    NpcTalkBook, TalkNpc, render_dialogue, talk,
};
use oteryn_protocol_oteryn::chat::{
    ChatDisposition, ChatIntent, ChatIntentResult, ChatRoom, ChatSpeaker, ChatSpeechMode,
};
use oteryn_protocol_oteryn::npc_service::NpcIntentDisposition;
use oteryn_simulation_determinism::SemanticTimeMicros;
use std::collections::{BTreeMap, HashMap};
use std::num::NonZeroU64;
use std::sync::atomic::{AtomicU64, Ordering};
pub mod public_channels;

/// Chat state refresh and retry cadence. Relay delivery can wake a connection earlier.
pub const CHAT_REFRESH: std::time::Duration = std::time::Duration::from_millis(250);

/// [`chat_in_premium_channel`] for a speaker without a Premium fence read: it reads as Free.
#[cfg(any(test, feature = "test-support"))]
pub fn chat_in_channel(
    chat: &ChatRuntime,
    runtime: &ChannelRuntimeV1,
    states: &ChannelSpellStates,
    actor: ExactActorRef,
    session: GameSessionId,
    intent: &ChatIntent,
    now: SemanticTimeMicros,
) -> ChatIntentResult {
    chat_in_premium_channel(
        chat,
        runtime,
        states,
        (actor, session),
        PremiumGate::CLOSED,
        intent,
        now,
    )
}

/// One intent of the admitted `actor`, under the runtime and spell-state locks the caller holds.
/// `premium` is the speaker's Premium gate (PREM-WIRE-1), read for the yell level gate.
#[cfg(any(test, feature = "test-support"))]
pub fn chat_in_premium_channel(
    chat: &ChatRuntime,
    runtime: &ChannelRuntimeV1,
    states: &ChannelSpellStates,
    (actor, session): (ExactActorRef, GameSessionId),
    premium: PremiumGate,
    intent: &ChatIntent,
    now: SemanticTimeMicros,
) -> ChatIntentResult {
    chat_with_quest_greetings(
        chat,
        runtime,
        states,
        (actor, session),
        premium,
        intent,
        now,
        None,
        None,
        |_| None,
    )
}

/// Source-owned conditional greetings use the admitted session's existing quest copy.
/// The caller releases the quest-cache mutex before this synchronous chat operation.
#[allow(
    clippy::too_many_arguments,
    reason = "the existing chat context and its read-only quest snapshot"
)]
pub fn chat_with_quest_greetings<R: std::ops::Deref<Target = ChannelRuntimeV1>>(
    chat: &ChatRuntime,
    mut runtime: R,
    states: &ChannelSpellStates,
    (actor, session): (ExactActorRef, GameSessionId),
    premium: PremiumGate,
    intent: &ChatIntent,
    now: SemanticTimeMicros,
    quest_tracks: Option<&BTreeMap<String, i64>>,
    quest_greeting: Option<&mut QuestGreetingRequest<'_>>,
    jimmy_greeting: impl FnOnce(&mut R) -> Option<Result<&'static str, NpcIntentDisposition>>,
) -> ChatIntentResult {
    let ChatIntent::Say { mode, text } = intent else {
        // Private and room lines never take the Channel path (`ComposedFreshAdmission::chat_relay`).
        return result(ChatDisposition::ChatUnavailable);
    };
    let Ok(text) = ChatText::parse(text) else {
        return result(ChatDisposition::Rejected);
    };
    let Some(mode) = speech_mode(*mode) else {
        return result(ChatDisposition::Rejected);
    };
    let visible = runtime.visible_players_and_npcs();
    let Some(speaker) = visible.players.iter().find(|entry| entry.actor == actor) else {
        return result(ChatDisposition::Rejected);
    };
    let (Some(generation), Ok(floor)) = (
        NonZeroU64::new(speaker.generation),
        u8::try_from(speaker.position.floor),
    ) else {
        return result(ChatDisposition::Rejected);
    };
    let at = ChatPosition {
        x: speaker.position.x,
        y: speaker.position.y,
        floor,
    };
    let speaker_id = ChatSpeaker {
        identity: actor.placement_identity(),
        generation,
    };
    let Ok(mut sessions) = chat.sessions.lock() else {
        return result(ChatDisposition::ChatUnavailable);
    };
    let Some(speaking) = sessions.get_mut(&session) else {
        return result(ChatDisposition::ChatUnavailable);
    };
    // An actor without cast facts has the level read at its chat admission.
    let gate = YellGate {
        level: states
            .get(&runtime, actor, session)
            .map_or(speaking.level, |state| state.character_facts().level),
        premium_current: premium.premium_current(),
    };
    if let Err(why) = speaking.limiter.admit_local(mode, gate, now) {
        return refusal(why);
    }
    let speaker_name = speaking.name.clone();
    let listeners = positioned_listeners(&runtime, &sessions);
    for (listener, heard) in local_listeners(mode, at, listeners.iter().copied()) {
        if let Some(entry) = sessions.get_mut(&listener) {
            entry.egress.push(local_line(
                speaker_id,
                &speaker_name,
                mode,
                &text,
                at,
                heard,
            ));
        }
    }
    if mode == SpeechMode::Say
        && let Some(book) = chat.npc_talk.get()
    {
        npc_answer(
            book,
            &chat.joins,
            &mut runtime,
            &mut sessions,
            session,
            at,
            &text,
            &listeners,
            quest_tracks,
            quest_greeting,
            jimmy_greeting,
        );
    }
    result(ChatDisposition::Ok)
}

/// The answer of a nearby NPC to a `say`, queued like any other local line (NPC-TALK-1).
#[allow(
    clippy::too_many_arguments,
    reason = "the answer's whole context under the chat lock"
)]
pub fn npc_answer<R: std::ops::Deref<Target = ChannelRuntimeV1>>(
    book: &NpcTalkBook,
    joins: &AtomicU64,
    runtime: &mut R,
    sessions: &mut HashMap<GameSessionId, ChatSession>,
    session: GameSessionId,
    at: ChatPosition,
    text: &ChatText,
    listeners: &[(GameSessionId, ChatPosition)],
    quest_tracks: Option<&BTreeMap<String, i64>>,
    quest_greeting: Option<&mut QuestGreetingRequest<'_>>,
    jimmy_greeting: impl FnOnce(&mut R) -> Option<Result<&'static str, NpcIntentDisposition>>,
) {
    let visible = runtime.visible_players_and_npcs();
    let mut spots = Vec::new();
    for npc in &visible.npcs {
        let (Some(entry), Ok(floor), Some(generation)) = (
            runtime.npc_key(npc.actor).and_then(|key| book.get(key)),
            u8::try_from(npc.position.floor),
            NonZeroU64::new(npc.generation),
        ) else {
            continue;
        };
        let position = ChatPosition {
            x: npc.position.x,
            y: npc.position.y,
            floor,
        };
        spots.push((npc.actor, generation, position, entry));
    }
    let npcs: Vec<TalkNpc<'_, ExactActorRef>> = spots
        .iter()
        .map(|(actor, _, position, entry)| TalkNpc {
            id: *actor,
            position: *position,
            entry,
        })
        .collect();
    let Some(speaking) = sessions.get_mut(&session) else {
        return;
    };
    if !speaking.npc_service {
        return;
    }
    let prior = speaking.engaged;
    let Some(mut reply) = talk(
        at,
        text,
        &npcs,
        &mut speaking.engaged,
        speaking.female_npc_speaker,
    ) else {
        return;
    };
    if prior != Some(reply.id)
        && speaking.engaged == Some(reply.id)
        && let Some(key) = runtime.npc_key(reply.id)
        && oteryn_gameplay_npc::quest_greetings::uses_quest_progress(key)
    {
        let Some(greeting) = oteryn_gameplay_npc::quest_greetings::select(key, quest_tracks) else {
            // Failed quest admission cannot fabricate a new/default branch. An
            // existing conversation remains intact, just as on a full NPC queue.
            speaking.engaged = prior;
            return;
        };
        reply.text = greeting.to_owned();
        reply.continuation.clear();
    }
    use oteryn_gameplay_quests::quest::reward_callbacks as rewards;
    if prior != Some(reply.id)
        && speaking.engaged == Some(reply.id)
        && runtime.npc_key(reply.id)
            == Some(oteryn_gameplay_dispatch_core::gameplay_transport::npc_command::GNOME_TROOPER)
        && let Some((_, _, p, _)) = spots.iter().find(|(actor, ..)| *actor == reply.id)
        && let Some(site) = rewards::parcel_outpost(p.x, p.y, i16::from(p.floor))
    {
        if !quest_tracks.is_some_and(|tracks| rewards::accepts_parcel(site, tracks)) {
            speaking.engaged = prior;
            return;
        }
        reply.text = rewards::PARCEL_GREETING.into();
        reply.continuation.clear();
    }
    let name = speaking.name.clone();
    if speaking.engaged.is_some_and(|npc| prior != Some(npc))
        && crowded(sessions, session, reply.id)
    {
        // The NPC is serving as many customers as it can: the greeting is not answered.
        if let Some(speaking) = sessions.get_mut(&session) {
            speaking.engaged = prior;
        }
        return;
    }
    if prior != Some(reply.id)
        && let Some(speaking) = sessions.get_mut(&session)
        && speaking.engaged == Some(reply.id)
    {
        if runtime.npc_key(reply.id)
            == Some(oteryn_gameplay_dispatch_core::gameplay_transport::npc_command::jimmy::npc())
            && let Some(result) = jimmy_greeting(runtime)
        {
            let Ok(line) = result else {
                speaking.engaged = prior;
                return;
            };
            reply.text = line.into();
            reply.continuation.clear();
        }
        speaking.joined = joins.fetch_add(1, Ordering::Relaxed) + 1;
    }
    let Some((actor, generation, position, entry)) =
        spots.iter().find(|(actor, ..)| *actor == reply.id)
    else {
        return;
    };
    let npc_speaker = ChatSpeaker {
        identity: actor.placement_identity(),
        generation: *generation,
    };
    if let Some(request) = quest_greeting
        && prior != Some(reply.id)
        && let Some(speaking) = sessions.get(&session)
        && speaking.engaged == Some(reply.id)
        && runtime.npc_key(reply.id).is_some_and(request.wanted)
    {
        request.greeting = Some(QuestGreeting {
            joined: speaking.joined,
            intent: oteryn_protocol_oteryn::npc_service::NpcTalkIntent {
                npc_actor: oteryn_protocol_oteryn::world_spatial_entities::EntityRef {
                    identity: npc_speaker.identity,
                    generation: generation.get(),
                },
                text: text.as_str().into(),
            },
            speaker: npc_speaker,
            npc_name: entry.name.clone(),
            position: *position,
            ordinary: reply
                .into_lines()
                .map(|line| render_dialogue(&line, &name))
                .collect(),
        });
        return;
    }
    let lines = reply.into_lines().map(|raw| render_dialogue(&raw, &name));
    deliver_npc_lines(
        sessions,
        npc_speaker,
        &entry.name,
        *position,
        listeners,
        lines,
    );
}

/// Which NPCs greet by quest state, and the greeting held for the one just met.
pub struct QuestGreetingRequest<'a> {
    pub wanted: &'a dyn Fn(&str) -> bool,
    pub greeting: Option<QuestGreeting>,
}

/// An opened conversation whose first line waits for the quest dialogue owner.
pub struct QuestGreeting {
    pub joined: u64,
    pub intent: oteryn_protocol_oteryn::npc_service::NpcTalkIntent,
    pub speaker: ChatSpeaker,
    pub npc_name: String,
    pub position: ChatPosition,
    pub ordinary: Vec<String>,
}

impl<H: SocialHost> SocialOwner<'_, '_, '_, '_, H> {
    pub async fn chat_speak(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        command_id: u64,
        intent: &ChatIntent,
    ) -> ChatIntentResult {
        // Only the fully fenced World owner handles private channels. A direct legacy call
        // cannot create another local room or bypass its durable receipt/Premium transaction.
        if matches!(intent, ChatIntent::PrivateChannel(_)) {
            return result(ChatDisposition::Rejected);
        }
        if let Some(wait_seconds) = self.staff_mute_wait(session).await {
            return ChatIntentResult {
                disposition: ChatDisposition::Muted,
                wait_seconds,
            };
        }
        let now = self.owner_now();
        if let Some(refused) = self.states.chat.pre_gate(session, intent, now) {
            return refused;
        }
        if let Some(result) = self
            .party_shared_xp_chat_command(actor, session, command_id, intent)
            .await
        {
            return result;
        }
        if matches!(intent, ChatIntent::Private { .. } | ChatIntent::Room { .. }) {
            return self.chat_relay(actor, session, intent, now).await;
        }
        // Only a yell reads the Premium gate; say and whisper never open the latch transaction.
        let premium = match intent {
            ChatIntent::Say {
                mode: ChatSpeechMode::Yell,
                ..
            } => self.host.session_premium_gate(session).await,
            _ => PremiumGate::CLOSED,
        };
        let (mut runtime, states) =
            oteryn_gameplay_dispatch_core::gameplay_transport::lock_runtime_and_spell_states(
                &self.runtime,
                &self.states.spell_states,
            )
            .await;
        let mut jimmy_remaining = None;
        use oteryn_gameplay_quests::quest::reward_callbacks::PARCEL_TRACK_PREFIX;
        let quest_tracks = self.states.quest_sessions.lock().ok().and_then(|sessions| {
            let copy = sessions.get(&session)?.copy.as_ref()?;
            jimmy_remaining = self.host.jimmy_remaining(copy.tracks());
            Some(
                oteryn_gameplay_npc::quest_greetings::CONDITIONAL_QUEST_TRACKS
                    .into_iter()
                    .filter_map(|key| copy.tracks().get(key).map(|value| (key.to_owned(), *value)))
                    .chain(
                        copy.tracks()
                            .range(PARCEL_TRACK_PREFIX.to_owned()..)
                            .take_while(|(key, _)| key.starts_with(PARCEL_TRACK_PREFIX))
                            .map(|(key, value)| (key.clone(), *value)),
                    )
                    .collect::<BTreeMap<_, _>>(),
            )
        });
        let (outcome, greeting) = {
            let mut request = QuestGreetingRequest {
                wanted: &|npc| self.host.has_quest_greeting(npc),
                greeting: None,
            };
            let outcome = chat_with_quest_greetings(
                &self.states.chat,
                &mut *runtime,
                &states,
                (actor, session),
                premium,
                intent,
                now,
                quest_tracks.as_ref(),
                Some(&mut request),
                |runtime| {
                    jimmy_remaining.map(|remaining| {
                        if states.is_dead(actor) {
                            Err(NpcIntentDisposition::Rejected)
                        } else {
                            self.host.greet_jimmy(runtime, remaining)
                        }
                    })
                },
            );
            (outcome, request.greeting)
        };
        if outcome.disposition == ChatDisposition::Ok
            && let ChatIntent::Say {
                mode: ChatSpeechMode::Say,
                text,
            } = intent
            && !states.is_dead(actor)
        {
            states
                .encounter_phases
                .answer_oberon(&mut runtime, actor, session, text);
        }
        if outcome.disposition == ChatDisposition::Ok
            && let ChatIntent::Say {
                mode: ChatSpeechMode::Say,
                text,
            } = intent
        {
            let _ = runtime.open_protected_boss(actor, session, text, now.get());
        }
        let Some(greeting) = greeting else {
            return outcome;
        };
        if let Ok(mut sessions) = self.states.chat.sessions.lock()
            && let Some(entry) = sessions.get_mut(&session)
        {
            entry.pending_greeting = Some(PendingLocalGreeting {
                command: command_id,
                speaker: greeting.speaker,
                npc_name: greeting.npc_name.clone(),
                position: greeting.position,
                committed: Vec::new(),
            });
        }
        drop(states);
        drop(runtime);
        let lines = match self
            .host
            .local_quest_greeting(actor, session, command_id, greeting.joined, greeting.intent)
            .await
        {
            Ok(Some(lines)) => lines,
            Ok(None) => greeting.ordinary,
            Err(()) => {
                if let Ok(mut sessions) = self.states.chat.sessions.lock()
                    && let Some(speaking) = sessions.get_mut(&session)
                    && speaking.joined == greeting.joined
                {
                    speaking.engaged = None;
                }
                return result(ChatDisposition::ChatUnavailable);
            }
        };
        let runtime = self.runtime.lock().await;
        let Ok(mut sessions) = self.states.chat.sessions.lock() else {
            return result(ChatDisposition::ChatUnavailable);
        };
        let listeners = positioned_listeners(&runtime, &sessions);
        deliver_npc_lines(
            &mut sessions,
            greeting.speaker,
            &greeting.npc_name,
            greeting.position,
            &listeners,
            lines,
        );
        if let Some(entry) = sessions.get_mut(&session) {
            entry.pending_greeting = None;
        }
        outcome
    }

    /// A private or room line that passed the gate: the sender's level (and vocation, for
    /// Advertising) from its cast facts under a brief hold of the Channel locks, the recipient
    /// from the durable root, then the relay. No lock is held across the recipient read, the
    /// Premium read or the send.
    pub async fn chat_relay(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        intent: &ChatIntent,
        now: SemanticTimeMicros,
    ) -> ChatIntentResult {
        let (room, recipient_name, text) = match intent {
            ChatIntent::Private {
                recipient_name,
                text,
            } => (None, Some(recipient_name), text),
            ChatIntent::Room { room, text } => (Some(*room), None, text),
            _ => return result(ChatDisposition::ChatUnavailable),
        };
        let Ok(text) = ChatText::parse(text) else {
            return result(ChatDisposition::Rejected);
        };
        let Some(relay) = self.states.chat.relay() else {
            return result(ChatDisposition::ChatUnavailable);
        };
        // An actor without cast facts has no vocation; its level is the one read at admission.
        let facts = {
            let runtime = self.runtime.lock().await;
            let states = self.states.spell_states.lock().await;
            states
                .get(&runtime, actor, session)
                .map(|state| state.character_facts().level)
        };
        let level = facts.unwrap_or_else(|| self.states.chat.level(session));
        let free = YellGate {
            level,
            premium_current: false,
        };
        let (recipient, visible_to_sender) = match (room, recipient_name) {
            (Some(room), _) => {
                // Only an under-level line to a room that needs it reads the Premium gate.
                let allowed = free.allows_room(room)
                    || YellGate {
                        level,
                        premium_current: self
                            .host
                            .session_premium_gate(session)
                            .await
                            .premium_current(),
                    }
                    .allows_room(room);
                if !allowed {
                    return result(ChatDisposition::LevelTooLow);
                }
                if room == ChatRoom::Advertising && facts.is_none() {
                    return result(ChatDisposition::NoVocation);
                }
                (None, true)
            }
            (None, Some(name)) => {
                if !free.allows_private() {
                    return result(ChatDisposition::LevelTooLow);
                }
                // A name that cannot be a Character name is no online Character either.
                let Ok(name) = CharacterName::parse(name) else {
                    return result(ChatDisposition::NotOnline);
                };
                // A chat command is never parked, so a busy holder is waited for here.
                let found = oteryn_gameplay_dispatch_core::gameplay_transport::AdmissionRetryBudget::for_command(self.root)
                    .retry_durability("chat_recipient", || async {
                        match self
                            .root
                            .read_chat_recipient_with_visibility(
                                self.character,
                                *self.world_id.as_bytes(),
                                &name,
                                Some(session),
                            )
                            .await
                        {
                            Ok(found) => Ok(Ok(found)),
                            Err(CharacterAuthorityError::Unavailable(error)) => Err(error),
                            Err(_) => Ok(Err(())),
                        }
                    })
                    .await;
                match found {
                    Ok(Ok(Some(recipient))) => {
                        (Some(recipient.character), recipient.visible_to_sender)
                    }
                    Ok(Ok(None)) => return result(ChatDisposition::NotOnline),
                    Ok(Err(())) | Err(_) => return result(ChatDisposition::ChatUnavailable),
                }
            }
            (None, None) => return result(ChatDisposition::ChatUnavailable),
        };
        let delivery = async {
            let unavailable = result(ChatDisposition::ChatUnavailable);
            let name =
                self.states
                    .chat
                    .relay_sender(session, room, recipient, visible_to_sender, now)?;
            let destination = match (room, recipient) {
                (Some(room), _) => RelayDestination::Room { room },
                (None, Some(recipient)) => {
                    let recipient = oteryn_protocol_oteryn::CharacterId::decode(&recipient)
                        .map_err(|_| unavailable)?;
                    RelayDestination::Private { recipient }
                }
                (None, None) => return Err(unavailable),
            };
            relay.send(destination, name, text).await.map_err(result)
        }
        .await;
        match (visible_to_sender, delivery) {
            (false, _) => result(ChatDisposition::NotOnline),
            (true, Ok(())) => result(ChatDisposition::Ok),
            (true, Err(refused)) => refused,
        }
    }
}
