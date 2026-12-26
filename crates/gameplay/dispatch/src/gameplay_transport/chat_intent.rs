//! `CHAT_INTENT` for local speech, private messages and World rooms (CHAT-WIRE-1, CHAT-2B,
//! CHAT-0 §3, §5 and §7).
//!
//! A thin runtime over the pure rules of `crate::chat`: one entry per admitted GameSession holds
//! the speaker name, the spam limiter, the open rooms and the undelivered-line queue. A `say`,
//! `whisper` or `yell` is admitted by the speaker's limiter and queued for every session of the
//! Channel that hears it; each connection drains its own queue into domain 12 deltas. Private and
//! room lines pass the same limiter before any lock, then go out over the World relay
//! (`super::chat_relay`), which hands every line it receives to [`ChatRuntime::deliver`]. Without
//! a configured, listening relay they answer `CHAT_UNAVAILABLE`. Spam offences and the mute
//! deadline are written per Character. Chat lines are transient.

#[path = "chat_intent/host.rs"]
pub(super) mod host;
mod item_actions;
mod private_echo;

use std::collections::{BTreeMap, HashMap};
use std::num::NonZeroU64;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

#[cfg(test)]
#[allow(unused_imports)]
use oteryn_protocol_oteryn::chat::ChatLine;
use oteryn_protocol_oteryn::chat::{
    ChatDisposition, ChatIntent, ChatIntentResult, ChatRoom, ChatSpeaker, ChatSpeechMode,
};
use oteryn_protocol_oteryn::npc_service::NpcIntentDisposition;
use oteryn_simulation_determinism::SemanticTimeMicros;

#[cfg(test)]
#[allow(unused_imports)]
use super::chat_relay::ChatRelay;
#[cfg(test)]
#[allow(unused_imports)]
use crate::chat::ChatRefusal;
use crate::chat::relay::RelayDestination;
#[cfg(test)]
#[allow(unused_imports)]
use crate::chat::relay::RelayLine;
use crate::chat::{
    ChatLimiter, ChatPosition, ChatText, SpeechMode, YellGate, local_line, local_listeners,
};
use crate::domain::character_name::CharacterName;
use crate::domain::premium::PremiumGate;
use crate::durability::character_authority::CharacterAuthorityError;
use crate::foundation::{ChannelRuntimeV1, ExactActorRef, GameSessionId};
use host::ChannelSpellStates;
use host::ComposedFreshAdmission;
use host::{NpcTalkBook, TalkNpc, npc_talk as talk, render_dialogue};
use oteryn_protocol_oteryn::chat::ChatRoomSet;

pub use oteryn_gameplay_dispatch_core::gameplay_transport::chat_intent::ChatRuntime;
use oteryn_gameplay_dispatch_core::gameplay_transport::chat_intent::{
    ChatSession, PendingLocalGreeting, crowded, deliver_npc_lines, positioned_listeners, refusal,
    result, speech_mode,
};

/// Chat state refresh and retry cadence. Relay delivery can wake a connection earlier.
pub const CHAT_REFRESH: std::time::Duration = std::time::Duration::from_millis(250);

#[path = "mount_voices.rs"]
mod mount_voices;

/// [`chat_in_premium_channel`] for a speaker without a Premium fence read: it reads as Free.
#[cfg(test)]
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
#[cfg(test)]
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
fn chat_with_quest_greetings<R: std::ops::Deref<Target = ChannelRuntimeV1>>(
    chat: &ChatRuntime,
    mut runtime: R,
    states: &ChannelSpellStates,
    (actor, session): (ExactActorRef, GameSessionId),
    premium: PremiumGate,
    intent: &ChatIntent,
    now: SemanticTimeMicros,
    quest_tracks: Option<&BTreeMap<String, i64>>,
    iriana: Option<&mut Option<IrianaGreeting>>,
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
            iriana,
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
fn npc_answer<R: std::ops::Deref<Target = ChannelRuntimeV1>>(
    book: &NpcTalkBook,
    joins: &AtomicU64,
    runtime: &mut R,
    sessions: &mut HashMap<GameSessionId, ChatSession>,
    session: GameSessionId,
    at: ChatPosition,
    text: &ChatText,
    listeners: &[(GameSessionId, ChatPosition)],
    quest_tracks: Option<&BTreeMap<String, i64>>,
    iriana: Option<&mut Option<IrianaGreeting>>,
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
        && runtime.npc_key(reply.id) == Some("oteryn:npc.gnome_trooper")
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
        if runtime.npc_key(reply.id) == Some("oteryn:npc.jimmy")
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
    if let Some(iriana) = iriana
        && prior != Some(reply.id)
        && let Some(speaking) = sessions.get(&session)
        && speaking.engaged == Some(reply.id)
        && runtime.npc_key(reply.id) == Some("oteryn:npc.iriana")
    {
        *iriana = Some(IrianaGreeting {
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

struct IrianaGreeting {
    joined: u64,
    intent: oteryn_protocol_oteryn::npc_service::NpcTalkIntent,
    speaker: ChatSpeaker,
    npc_name: String,
    position: ChatPosition,
    ordinary: Vec<String>,
}

impl ComposedFreshAdmission<'_, '_, '_> {
    /// Settles any new offence while the Character's lease is still held.
    pub(super) async fn persist_chat_mute(&self, session: GameSessionId) -> bool {
        let pending = self.states.chat.sessions.lock().ok().and_then(|sessions| {
            let chat = sessions.get(&session)?;
            let until = chat.limiter.mute_deadline()?;
            (chat.saved_mute_deadline != Some(until))
                .then(|| (until, chat.limiter.offence_times().collect::<Vec<_>>()))
        });
        let Some((until, offences)) = pending else {
            return true;
        };
        let retry = host::AdmissionRetryBudget::for_command(self.root);
        let saved = retry
            .retry_command_guard(async || {
                let store = crate::durability::fresh_admission::FreshAdmissionStore::from_root(
                    self.root.clone(),
                );
                let (current, _) = store.current_session_at(session).await?;
                let Some(fence) = host::item_fence_of(current) else {
                    return Ok(false);
                };
                self.root
                    .chat_spam_mute(
                        self.character,
                        self.holder,
                        fence,
                        Some((until, offences.clone())),
                    )
                    .await
                    .map(|state| state.is_some())
            })
            .await;
        // A House session is outside the Channel/Instance session fence: its mute stays
        // in memory and release must not retry it forever (as `save_wheel_gift`).
        let Ok(saved) = saved else {
            return false;
        };
        if !saved {
            return true;
        }
        if let Ok(mut sessions) = self.states.chat.sessions.lock()
            && let Some(chat) = sessions.get_mut(&session)
            && chat.limiter.mute_deadline() == Some(until)
        {
            chat.saved_mute_deadline = Some(until);
        }
        true
    }

    /// The speaker name, CharacterId and level of `session`'s Character from the durable root,
    /// read once per session. A Character without a progression row is level 1; a failed read
    /// leaves the session unadmitted, so its next open reads again.
    pub(super) async fn chat_speaker_name(
        &self,
        session: GameSessionId,
    ) -> Option<(String, [u8; 16], u32)> {
        let retry = host::AdmissionRetryBudget::for_foreground_command(self.root).ok()?;
        Box::pin(self.chat_speaker_name_with_budget(session, &retry))
            .await
            .ok()
    }

    /// Named visibility shares one budget across its bounded interest set. Only
    /// holder contention retries; absent names and invalid authority fail closed.
    pub(super) async fn chat_speaker_name_with_budget(
        &self,
        session: GameSessionId,
        retry: &host::AdmissionRetryBudget<'_>,
    ) -> Result<(String, [u8; 16], u32), host::AdmissionRefusal> {
        let facts = self.chat_speaker_facts_with_budget(session, retry).await?;
        Ok((
            facts.name.as_str().to_owned(),
            *facts.character.as_bytes(),
            facts.level,
        ))
    }

    async fn chat_speaker_facts_with_budget(
        &self,
        session: GameSessionId,
        retry: &host::AdmissionRetryBudget<'_>,
    ) -> Result<crate::durability::character_chat_name::SessionChatSpeaker, host::AdmissionRefusal>
    {
        use host::AdmissionRefusal;

        retry
            .retry_unavailable(async || {
                self.root
                    .observe_session_chat_speaker(self.character, session)
                    .await
                    .map_err(|error| match error {
                        CharacterAuthorityError::Unavailable(error) => {
                            if host::transient_preparation(&host::periodic_read_contention(
                                "chat_speaker_fence",
                                error,
                            )) {
                                AdmissionRefusal::Unavailable
                            } else {
                                AdmissionRefusal::Rejected
                            }
                        }
                        _ => AdmissionRefusal::Rejected,
                    })
            })
            .await?
            .ok_or(AdmissionRefusal::Rejected)
    }

    /// Opens (or keeps) the chat state of `session` and answers its open rooms (the snapshot).
    pub(super) async fn chat_open(&self, session: GameSessionId) -> ChatRoomSet {
        if self.states.chat.knows(session) {
            self.states.chat.refresh(session);
        } else {
            let _ = self.ensure_chat_open(session).await;
        }
        self.states.chat.show_rooms(session)
    }

    pub(super) async fn ensure_chat_open(
        &self,
        session: GameSessionId,
    ) -> Result<(), host::AdmissionRefusal> {
        if !self.states.chat.knows(session) {
            let retry = host::AdmissionRetryBudget::for_foreground_command(self.root)
                .map_err(|_| host::AdmissionRefusal::Unavailable)?;
            let (facts, limiter) = self.chat_admission_details(session, &retry).await?;
            self.states.chat.admit_limiter(
                session,
                facts.name.as_str(),
                Some(*facts.character.as_bytes()),
                limiter,
            );
            self.states.chat.admit_level(session, facts.level);
        }
        if self.states.chat.knows(session) {
            self.states.analyser.bind_chat(
                &self.states.chat,
                self.active_generation
                    .and_then(|active| active.native_gameplay()),
            );
            self.states.spell_states.lock().await.analyser = Arc::clone(&self.states.analyser);
        }
        Ok(())
    }

    /// The speaker details plus a spam limiter restored from the Character's durable
    /// offence history and mute deadline (CHAT-0 §6: a mute survives a fresh relog).
    pub(super) async fn chat_admission_details(
        &self,
        session: GameSessionId,
        retry: &host::AdmissionRetryBudget<'_>,
    ) -> Result<
        (
            crate::durability::character_chat_name::SessionChatSpeaker,
            ChatLimiter,
        ),
        host::AdmissionRefusal,
    > {
        let facts = self.chat_speaker_facts_with_budget(session, retry).await?;
        let (db_now, offences, until) = facts.spam_mute.clone();
        let now = self.owner_now();
        let mut limiter = ChatLimiter::new(now);
        limiter.restore_mute(now, db_now, offences, until);
        Ok((facts, limiter))
    }

    pub(super) async fn chat_speak(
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
            } => self.session_premium_gate(session).await,
            _ => PremiumGate::CLOSED,
        };
        let (mut runtime, states) =
            host::lock_runtime_and_spell_states(&self.runtime, &self.states.spell_states).await;
        let mut jimmy_remaining = None;
        use oteryn_gameplay_quests::quest::reward_callbacks::PARCEL_TRACK_PREFIX;
        let quest_tracks = self.states.quest_sessions.lock().ok().and_then(|sessions| {
            let copy = sessions.get(&session)?.copy.as_ref()?;
            jimmy_remaining = host::jimmy_remaining(copy.tracks());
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
        let mut iriana = None;
        let outcome = chat_with_quest_greetings(
            &self.states.chat,
            &mut *runtime,
            &states,
            (actor, session),
            premium,
            intent,
            now,
            quest_tracks.as_ref(),
            Some(&mut iriana),
            |runtime| {
                jimmy_remaining.map(|remaining| {
                    if states.is_dead(actor) {
                        Err(NpcIntentDisposition::Rejected)
                    } else {
                        host::greet_jimmy(self, runtime, remaining)
                    }
                })
            },
        );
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
        let Some(greeting) = iriana else {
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
        let lines = match host::local_iriana_greeting(
            self,
            actor,
            session,
            command_id,
            greeting.joined,
            greeting.intent,
        )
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
    async fn chat_relay(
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
                        premium_current: self.session_premium_gate(session).await.premium_current(),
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
                let found = host::AdmissionRetryBudget::for_command(self.root)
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

#[cfg(test)]
#[allow(clippy::expect_used, clippy::panic, reason = "test fixtures")]
mod tests {
    use super::*;
    use crate::gameplay_transport::actor_spell::tests::runtime_with_capacity;
    use crate::gameplay_transport::npc_talk::NpcTalkEntry;
    use oteryn_protocol_oteryn::chat::ChatRoom;

    const BASE: SemanticTimeMicros = SemanticTimeMicros::from_micros(1_000_000);

    fn session_of(tag: u8) -> GameSessionId {
        GameSessionId::decode(&[
            0x01, 0x90, 0x00, 0x00, 0x00, tag, 0x70, 0x00, 0x80, 0x00, 0, 0, 0, 0, 0, tag,
        ])
        .expect("session")
    }

    /// Two admitted, positioned players at the entry tile; `far` is then walked east.
    fn two_players(
        far: u32,
    ) -> (
        ChannelRuntimeV1,
        ChatRuntime,
        (ExactActorRef, GameSessionId),
        (ExactActorRef, GameSessionId),
    ) {
        let (mut runtime, first, first_session) = runtime_with_capacity(0x71, 3);
        let second_session = session_of(0x72);
        let reservation = runtime
            .reserve_fresh_session(second_session)
            .expect("reserve");
        let second = runtime.commit_fresh_session(reservation).expect("commit");
        for actor in [first, second] {
            runtime
                .initialize_first_entry_position(actor)
                .expect("position");
        }
        for _ in 0..far {
            let at = runtime.read_actor_position(second).expect("position");
            let mut next = at.position();
            next.x += 1;
            runtime
                .borrow_movement_position()
                .commit_cardinal(at, next)
                .expect("step");
        }
        let chat = ChatRuntime::default();
        chat.admit(first_session, "Aela", BASE);
        chat.admit(second_session, "Bryn", BASE);
        (
            runtime,
            chat,
            (first, first_session),
            (second, second_session),
        )
    }

    #[test]
    fn monster_speech_outbox_preserves_text_exact_actor_and_yell_reach() -> Result<(), String> {
        use crate::content::creature_policy::CompiledCreaturePolicies;
        use crate::content::{ProjectV2SpeechMode, ProjectV2Voice};

        std::thread::Builder::new()
            .stack_size(64 << 20)
            .spawn(|| -> Result<(), String> {
                let (mut runtime, chat, (near_actor, near), (_, far)) = two_players(10);
                let pin = runtime.content_pin();
                let manifest = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                    .join("../../../content/spells.manifest.json");
                let native = crate::content::native_gameplay::retained_callback_native_fixture_at(
                    pin.world_id(),
                    &manifest,
                );
                let key = "oteryn:creature.rat";
                let policy = native
                    .policies()
                    .policies()
                    .iter()
                    .find(|policy| policy.definition_key == key)
                    .ok_or("Rat policy is missing")?;
                let policies = CompiledCreaturePolicies::from_active_artifact(
                    pin.server_artifact_digest(),
                    vec![policy.as_ref().clone()],
                )
                .map_err(|error| format!("{error:?}"))?;
                runtime
                    .install_companion_policies(policies)
                    .map_err(|error| format!("{error:?}"))?;
                let mut source = runtime
                    .read_actor_position(near_actor)
                    .map_err(|error| format!("{error:?}"))?
                    .position();
                source.x += 1;
                let rat = runtime
                    .spawn_arena_opponent(key, source, |_, _| Some(true))
                    .map_err(|error| format!("{error:?}"))?;
                let mut voice = ProjectV2Voice {
                    text: "Meep!".to_owned(),
                    mode: ProjectV2SpeechMode::Say,
                };
                chat.publish_monster_speech(&runtime, rat, &voice);
                let lines = chat.drain(near);
                assert!(matches!(lines.as_slice(), [ChatLine::Local {
                    speaker, speaker_name, mode: ChatSpeechMode::MonsterSay, text, ..
                }] if speaker.identity == rat.placement_identity()
                    && speaker.generation.get() == rat.actor_local_generation()
                    && speaker_name == &policy.display_name && text == &voice.text));
                assert!(chat.drain(far).is_empty());

                voice.mode = ProjectV2SpeechMode::Yell;
                chat.publish_monster_speech(&runtime, rat, &voice);
                assert_eq!(chat.drain(near), lines);
                assert_eq!(chat.drain(far), lines);

                runtime
                    .remove_arena_opponent(rat)
                    .map_err(|error| format!("{error:?}"))?;
                chat.publish_monster_speech(&runtime, rat, &voice);
                assert!(chat.drain(near).is_empty() && chat.drain(far).is_empty());
                Ok(())
            })
            .map_err(|error| error.to_string())?
            .join()
            .map_err(|_| "speech fixture thread panicked".to_owned())?
    }

    fn say(text: &str) -> ChatIntent {
        ChatIntent::Say {
            mode: ChatSpeechMode::Say,
            text: text.to_owned(),
        }
    }

    fn speak(
        chat: &ChatRuntime,
        runtime: &ChannelRuntimeV1,
        who: (ExactActorRef, GameSessionId),
        intent: &ChatIntent,
        now: SemanticTimeMicros,
    ) -> ChatIntentResult {
        chat_in_channel(
            chat,
            runtime,
            &ChannelSpellStates::default(),
            who.0,
            who.1,
            intent,
            now,
        )
    }

    fn texts(lines: Vec<ChatLine>) -> Vec<(String, String)> {
        lines
            .into_iter()
            .map(|line| match line {
                ChatLine::Local {
                    speaker_name, text, ..
                } => (speaker_name, text),
                other => panic!("unexpected line {other:?}"),
            })
            .collect()
    }

    #[test]
    fn a_say_is_heard_by_the_nearby_session_and_by_the_speaker() {
        let (runtime, chat, first, second) = two_players(0);
        let done = speak(&chat, &runtime, first, &say("hello"), BASE);
        assert_eq!(done, result(ChatDisposition::Ok));
        let expected = vec![("Aela".to_owned(), "hello".to_owned())];
        assert_eq!(texts(chat.drain(second.1)), expected);
        assert_eq!(texts(chat.drain(first.1)), expected);
        assert!(chat.drain(second.1).is_empty());
    }

    #[test]
    fn a_say_out_of_range_is_not_heard() {
        let (runtime, chat, first, second) = two_players(40);
        let done = speak(&chat, &runtime, first, &say("hello"), BASE);
        assert_eq!(done, result(ChatDisposition::Ok));
        assert!(chat.drain(second.1).is_empty());
        assert_eq!(chat.drain(first.1).len(), 1);
    }

    #[test]
    fn the_channel_path_never_sends_a_relay_line() {
        let (runtime, chat, first, second) = two_players(0);
        let private = ChatIntent::Private {
            recipient_name: "Bryn".to_owned(),
            text: "psst".to_owned(),
        };
        assert_eq!(
            speak(&chat, &runtime, first, &private, BASE),
            result(ChatDisposition::ChatUnavailable)
        );
        assert!(chat.drain(second.1).is_empty());
    }

    #[test]
    fn unusable_text_is_rejected_and_not_delivered() {
        let (runtime, chat, first, second) = two_players(0);
        for text in ["", "   ", "bell\u{7}"] {
            assert_eq!(
                speak(&chat, &runtime, first, &say(text), BASE),
                result(ChatDisposition::Rejected)
            );
        }
        assert!(chat.drain(second.1).is_empty());
    }

    #[test]
    fn a_yell_needs_level_twenty() {
        let (runtime, chat, first, second) = two_players(0);
        let yell = ChatIntent::Say {
            mode: ChatSpeechMode::Yell,
            text: "hey".to_owned(),
        };
        assert_eq!(
            speak(&chat, &runtime, first, &yell, BASE),
            result(ChatDisposition::LevelTooLow)
        );
        assert!(chat.drain(second.1).is_empty());
        // A speaker without cast facts yells at the level read at its admission.
        chat.admit_level(first.1, 20);
        assert_eq!(chat.level(first.1), 20);
        assert_eq!(
            speak(&chat, &runtime, first, &yell, BASE),
            result(ChatDisposition::Ok)
        );
        assert_eq!(chat.drain(second.1).len(), 1);
    }

    #[test]
    fn spam_exhausts_and_then_mutes() {
        let (runtime, chat, first, _) = two_players(0);
        let mut dispositions = Vec::new();
        for _ in 0..8 {
            dispositions.push(speak(&chat, &runtime, first, &say("x"), BASE).disposition);
        }
        assert_eq!(dispositions[0], ChatDisposition::Ok);
        assert!(
            dispositions
                .iter()
                .any(|d| matches!(d, ChatDisposition::Exhausted | ChatDisposition::Muted)),
            "{dispositions:?}"
        );
    }

    #[test]
    fn the_pre_gate_refuses_a_flood_without_the_channel_and_takes_no_line() {
        let (runtime, chat, first, _) = two_players(0);
        assert!(chat.pre_gate(first.1, &say("x"), BASE).is_none());
        // The gate takes no line: four lines still pass through the full path.
        for _ in 0..4 {
            assert_eq!(
                speak(&chat, &runtime, first, &say("x"), BASE).disposition,
                ChatDisposition::Ok
            );
        }
        let refused = chat
            .pre_gate(first.1, &say("x"), BASE)
            .expect("empty bucket");
        assert_eq!(refused.disposition, ChatDisposition::Muted);
        assert!(chat.muted_cast(first.1, BASE).is_some());
        assert!(chat.pre_gate(first.1, &say("x"), BASE).is_some());
        // Unusable text is refused before the Channel and takes no line.
        assert_eq!(
            chat.pre_gate(first.1, &say("   "), BASE)
                .expect("blank")
                .disposition,
            ChatDisposition::Rejected
        );
        // An unknown session (its chat open failed) is refused before the Channel.
        assert_eq!(
            chat.pre_gate(session_of(0x7f), &say("x"), BASE)
                .expect("unknown session")
                .disposition,
            ChatDisposition::ChatUnavailable
        );
    }

    #[test]
    fn without_a_relay_room_and_private_lines_are_unavailable() {
        let (_runtime, chat, first, _) = two_players(0);
        let unserved = [
            ChatIntent::Private {
                recipient_name: "Other".to_owned(),
                text: "x".to_owned(),
            },
            ChatIntent::Room {
                room: ChatRoom::World,
                text: "x".to_owned(),
            },
            ChatIntent::OpenRoom(ChatRoom::Help),
        ];
        for intent in &unserved {
            for session in [first.1, session_of(0x7f)] {
                assert_eq!(
                    chat.pre_gate(session, intent, BASE)
                        .expect("refused before the Channel")
                        .disposition,
                    ChatDisposition::ChatUnavailable,
                    "{intent:?}"
                );
            }
        }
        // Closing a room is answered outright; an unknown session has no rooms.
        let close = ChatIntent::CloseRoom(ChatRoom::Help);
        assert_eq!(
            chat.pre_gate(first.1, &close, BASE).map(|r| r.disposition),
            Some(ChatDisposition::Ok)
        );
        assert_eq!(
            chat.pre_gate(session_of(0x7f), &close, BASE)
                .map(|r| r.disposition),
            Some(ChatDisposition::ChatUnavailable)
        );
        assert_eq!(chat.take_rooms_change(first.1), None);
        // No line was taken: a say still passes the gate.
        assert!(chat.pre_gate(first.1, &say("x"), BASE).is_none());
    }

    /// Runs `test` with a relay installed in `chat` (ready when `ready`), inside a Tokio runtime
    /// for the relay's lazy pool. The pool never connects.
    fn with_relay(chat: &ChatRuntime, ready: bool, test: impl FnOnce()) {
        use std::str::FromStr as _;
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime");
        let _context = runtime.enter();
        let ring = crate::chat::relay::RelayKeyRing::new(vec![crate::chat::relay::RelayKey::new(
            1, 0, [1; 32],
        )])
        .expect("ring");
        let options =
            sqlx::postgres::PgConnectOptions::from_str("postgresql://nobody@127.0.0.1:1/none")
                .expect("options");
        let relay = ChatRelay::new(ring, character(0x01), options).expect("relay");
        if ready {
            relay.force_ready(1_000_000);
        }
        chat.install_relay(Arc::new(relay));
        test();
    }

    fn room_intent(room: ChatRoom, text: &str) -> ChatIntent {
        ChatIntent::Room {
            room,
            text: text.to_owned(),
        }
    }

    fn character(marker: u8) -> [u8; 16] {
        let mut bytes = [marker; 16];
        bytes[6] = 0x70;
        bytes[8] = 0x80;
        bytes
    }

    pub(super) fn relayed(destination: RelayDestination, sender: &str, text: &str) -> RelayLine {
        RelayLine {
            message_id: [9; 16],
            sent_at_micros: 1,
            destination,
            sender_name: CharacterName::parse(sender).expect("name"),
            text: ChatText::parse(text).expect("text"),
        }
    }

    #[test]
    fn rooms_open_and_close_and_their_client_view_follows() {
        let (_runtime, chat, first, _) = two_players(0);
        with_relay(&chat, false, || {
            assert_eq!(chat.show_rooms(first.1), ChatRoomSet::default());
            let open = ChatIntent::OpenRoom(ChatRoom::Help);
            assert_eq!(
                chat.pre_gate(first.1, &open, BASE).map(|r| r.disposition),
                Some(ChatDisposition::Ok)
            );
            let changed = chat.take_rooms_change(first.1).expect("changed");
            assert!(changed.contains(ChatRoom::Help));
            assert_eq!(chat.take_rooms_change(first.1), None);
            // Opening again changes nothing.
            chat.pre_gate(first.1, &open, BASE);
            assert_eq!(chat.take_rooms_change(first.1), None);
            chat.pre_gate(first.1, &ChatIntent::CloseRoom(ChatRoom::Help), BASE);
            assert_eq!(
                chat.take_rooms_change(first.1),
                Some(ChatRoomSet::default())
            );
            // A reconnect keeps the open rooms.
            chat.pre_gate(first.1, &open, BASE);
            chat.admit(first.1, "Aela", BASE);
            assert!(chat.show_rooms(first.1).contains(ChatRoom::Help));
        });
    }

    #[test]
    fn the_relay_pre_gate_refuses_before_the_channel() {
        let (_runtime, chat, first, _) = two_players(0);
        // Not ready: unavailable, even for an open room.
        with_relay(&chat, false, || {
            chat.pre_gate(first.1, &ChatIntent::OpenRoom(ChatRoom::Help), BASE);
            assert_eq!(
                chat.pre_gate(first.1, &room_intent(ChatRoom::Help, "x"), BASE)
                    .map(|r| r.disposition),
                Some(ChatDisposition::ChatUnavailable)
            );
        });
        let (_runtime, chat, first, _) = two_players(0);
        with_relay(&chat, true, || {
            assert_eq!(
                chat.pre_gate(first.1, &room_intent(ChatRoom::Help, "   "), BASE)
                    .map(|r| r.disposition),
                Some(ChatDisposition::Rejected)
            );
            assert_eq!(
                chat.pre_gate(first.1, &room_intent(ChatRoom::Help, "x"), BASE)
                    .map(|r| r.disposition),
                Some(ChatDisposition::RoomNotOpen)
            );
            chat.pre_gate(first.1, &ChatIntent::OpenRoom(ChatRoom::Help), BASE);
            assert!(
                chat.pre_gate(first.1, &room_intent(ChatRoom::Help, "x"), BASE)
                    .is_none()
            );
            let private = ChatIntent::Private {
                recipient_name: "Bryn".to_owned(),
                text: "x".to_owned(),
            };
            // The relay lines share the bucket: a flood ends in a mute before the Channel.
            let mut refused = None;
            for _ in 0..8 {
                refused = chat.pre_gate(first.1, &private, BASE);
                if refused.is_some() {
                    break;
                }
            }
            assert_eq!(refused.map(|r| r.disposition), Some(ChatDisposition::Muted));
            assert!(chat.muted_cast(first.1, BASE).is_some());
        });
    }

    #[test]
    fn a_private_line_to_oneself_is_rejected_and_recipients_are_limited() {
        let (_runtime, chat, first, _) = two_players(0);
        chat.admit_as(first.1, "Aela", Some(character(0x31)), BASE);
        assert_eq!(
            chat.relay_sender(first.1, None, Some(character(0x31)), true, BASE)
                .err()
                .map(|r| r.disposition),
            Some(ChatDisposition::Rejected)
        );
        for marker in 0..20 {
            assert!(
                chat.relay_sender(first.1, None, Some(character(0x40 + marker)), true, BASE)
                    .is_ok()
            );
        }
        // An earlier recipient is no new one.
        assert!(
            chat.relay_sender(first.1, None, Some(character(0x40)), true, BASE)
                .is_ok()
        );
        assert_eq!(
            chat.relay_sender(first.1, None, Some(character(0x60)), true, BASE)
                .err()
                .map(|r| r.disposition),
            Some(ChatDisposition::Muted)
        );
        assert_eq!(
            chat.relay_sender(session_of(0x7f), None, None, true, BASE)
                .err()
                .map(|r| r.disposition),
            Some(ChatDisposition::ChatUnavailable)
        );
    }

    #[test]
    fn one_advertising_line_per_interval() {
        let (_runtime, chat, first, _) = two_players(0);
        let advertising = Some(ChatRoom::Advertising);
        let name = chat
            .relay_sender(first.1, advertising, None, true, BASE)
            .expect("first line");
        assert_eq!(name.as_str(), "Aela");
        assert_eq!(
            chat.relay_sender(first.1, advertising, None, true, BASE)
                .err()
                .map(|r| r.disposition),
            Some(ChatDisposition::Exhausted)
        );
        let later = SemanticTimeMicros::from_micros(BASE.get() + 120_000_000);
        assert!(
            chat.relay_sender(first.1, advertising, None, true, later)
                .is_ok()
        );
        // Other rooms have no interval.
        assert!(
            chat.relay_sender(first.1, Some(ChatRoom::Help), None, true, BASE)
                .is_ok()
        );
    }

    #[test]
    fn relayed_lines_reach_the_recipient_and_the_open_rooms_only() {
        let (_runtime, chat, first, second) = two_players(0);
        chat.admit_as(first.1, "Aela", Some(character(0x31)), BASE);
        chat.admit_as(second.1, "Bryn", Some(character(0x32)), BASE);
        let recipient =
            oteryn_protocol_oteryn::CharacterId::decode(&character(0x32)).expect("character");
        chat.deliver(&relayed(
            RelayDestination::Private { recipient },
            "Cora",
            "psst",
        ));
        assert_eq!(
            chat.drain(second.1),
            vec![ChatLine::Private {
                speaker_name: "Cora".to_owned(),
                text: "psst".to_owned(),
            }]
        );
        assert!(chat.drain(first.1).is_empty());
        with_relay(&chat, false, || {
            chat.pre_gate(first.1, &ChatIntent::OpenRoom(ChatRoom::English), BASE);
        });
        chat.deliver(&relayed(
            RelayDestination::Room {
                room: ChatRoom::English,
            },
            "Cora",
            "sell",
        ));
        assert_eq!(
            chat.drain(first.1),
            vec![ChatLine::Room {
                room: ChatRoom::English,
                speaker_name: "Cora".to_owned(),
                text: "sell".to_owned(),
            }]
        );
        assert!(chat.drain(second.1).is_empty());
    }

    /// `chat_speak` without the async locks: the pre-gate, then the full Channel path, counting
    /// how often the full path (runtime and spell-state locks, entity clone) is entered.
    fn attempt(
        chat: &ChatRuntime,
        runtime: &ChannelRuntimeV1,
        who: (ExactActorRef, GameSessionId),
        intent: &ChatIntent,
        now: SemanticTimeMicros,
        channel_work: &mut u32,
    ) -> ChatIntentResult {
        if let Some(refused) = chat.pre_gate(who.1, intent, now) {
            return refused;
        }
        *channel_work += 1;
        speak(chat, runtime, who, intent, now)
    }

    #[test]
    fn repeated_under_level_yells_hit_the_limiter_before_the_channel() {
        let (runtime, chat, first, second) = two_players(0);
        let yell = ChatIntent::Say {
            mode: ChatSpeechMode::Yell,
            text: "hey".to_owned(),
        };
        let mut channel_work = 0;
        let mut dispositions = Vec::new();
        for _ in 0..16 {
            dispositions
                .push(attempt(&chat, &runtime, first, &yell, BASE, &mut channel_work).disposition);
        }
        // One full-path refusal, three refusals at the gate (each takes a line), then the empty
        // bucket starts the offence at the gate and the mute holds the rest there.
        assert_eq!(channel_work, 1);
        assert_eq!(dispositions[..4], [ChatDisposition::LevelTooLow; 4]);
        assert!(
            dispositions[4..]
                .iter()
                .all(|d| *d == ChatDisposition::Muted),
            "{dispositions:?}"
        );
        assert!(chat.muted_cast(first.1, BASE).is_some());
        assert!(chat.drain(second.1).is_empty());
        // The yells took the lines: a say is refused at the gate too.
        assert_eq!(
            attempt(&chat, &runtime, first, &say("x"), BASE, &mut channel_work).disposition,
            ChatDisposition::Muted
        );
        assert_eq!(channel_work, 1);
    }

    #[test]
    fn a_sustained_under_level_yell_flood_rarely_reaches_the_channel() {
        let (runtime, chat, first, _) = two_players(0);
        let yell = ChatIntent::Say {
            mode: ChatSpeechMode::Yell,
            text: "hey".to_owned(),
        };
        let mut channel_work = 0;
        let mut muted = 0;
        // One yell every 50 ms for ten minutes: 12,000 attempts.
        for step in 0..12_000_u64 {
            let now = SemanticTimeMicros::from_micros(BASE.get() + step * 50_000);
            let done = attempt(&chat, &runtime, first, &yell, now, &mut channel_work);
            assert_ne!(done.disposition, ChatDisposition::Ok);
            if done.disposition == ChatDisposition::Muted {
                muted += 1;
            }
        }
        // Each full-path refusal is followed by an offence whose mute grows as 5 s x n^2, so the
        // Channel sees a handful of attempts, not one per refill interval (240).
        assert!(channel_work <= 8, "{channel_work}");
        assert!(muted > 11_000, "{muted}");
    }

    #[test]
    fn a_muted_session_cannot_cast_until_the_mute_ends() {
        let (runtime, chat, first, second) = two_players(0);
        assert!(chat.muted_cast(first.1, BASE).is_none());
        for _ in 0..8 {
            speak(&chat, &runtime, first, &say("x"), BASE);
        }
        let outcome = chat.muted_cast(first.1, BASE).expect("muted cast");
        assert_eq!(
            outcome.disposition,
            oteryn_protocol_oteryn::actor_spell::SpellCastDisposition::Rejected
        );
        // Only the spammer is muted, and an unknown session is never held back.
        assert!(chat.muted_cast(second.1, BASE).is_none());
        assert!(chat.muted_cast(session_of(0x7f), BASE).is_none());
        let later = SemanticTimeMicros::from_micros(BASE.get() + 600_000_000);
        assert!(chat.muted_cast(first.1, later).is_none());
    }

    #[test]
    fn reaudit_mount_sounds() {
        let (runtime, chat, first, second) = two_players(0);
        chat.select_mount_sounds(first.1, true);
        chat.select_mount_sounds(second.1, true);
        chat.mount_voice(&runtime, first.0, first.1, 370, BASE.get(), 199);
        assert!(matches!(
            chat.peek_line(first.1),
            Some(ChatLine::Local {
                mode: ChatSpeechMode::MonsterSay,
                ..
            })
        ));
        assert_eq!(texts(chat.drain(first.1))[0].1, "Groar");
        assert_eq!(texts(chat.drain(second.1))[0].1, "Groar");
        chat.mount_voice(&runtime, first.0, first.1, 370, BASE.get(), 199);
        assert!(chat.drain(first.1).is_empty());
        chat.mount_voice(&runtime, first.0, first.1, 0, BASE.get() + 8_000_000, 199);
        assert!(chat.drain(first.1).is_empty());
        chat.mount_voice(&runtime, first.0, first.1, 370, BASE.get() + 16_000_000, 48);
        assert!(chat.drain(first.1).is_empty());
        chat.select_mount_sounds(second.1, false);
        chat.mount_voice(
            &runtime,
            first.0,
            first.1,
            370,
            BASE.get() + 24_000_000,
            199,
        );
        assert_eq!(chat.drain(first.1).len(), 1);
        assert!(chat.drain(second.1).is_empty());
        let (runtime, chat, first, second) = two_players(9);
        chat.select_mount_sounds(first.1, true);
        chat.select_mount_sounds(second.1, true);
        chat.mount_voice(&runtime, first.0, first.1, 370, BASE.get(), 199);
        assert_eq!(chat.drain(first.1).len(), 1);
        assert!(chat.drain(second.1).is_empty());
    }

    #[test]
    fn house_handoff_preserves_chat_mute_deadline_and_closes_contextual_egress() {
        let (runtime, chat, first, _) = two_players(0);
        for _ in 0..8 {
            speak(&chat, &runtime, first, &say("x"), BASE);
        }
        assert!(chat.muted_cast(first.1, BASE).is_some());
        chat.set_npc_service(first.1);
        let deadline = chat.active_mute_wait(first.1, BASE);
        let destination = session_of(0x7e);
        assert!(chat.transfer_house_session(first.1, destination, [99; 16]));
        assert!(!chat.knows(first.1));
        assert_eq!(chat.active_mute_wait(destination, BASE), deadline);
        assert!(chat.muted_cast(destination, BASE).is_some());
        assert!(chat.drain(destination).is_empty());
        assert!(
            !chat
                .sessions
                .lock()
                .expect("owner")
                .get(&destination)
                .expect("successor")
                .npc_service
        );
        assert!(chat.transfer_house_session(first.1, destination, [99; 16]));
        let later = SemanticTimeMicros::from_micros(BASE.get() + 600_000_000);
        assert!(chat.muted_cast(destination, later).is_none());
    }

    #[test]
    fn an_unadmitted_session_cannot_speak() {
        let (runtime, _, first, _) = two_players(0);
        let stranger = ChatRuntime::default();
        assert_eq!(
            speak(&stranger, &runtime, first, &say("hello"), BASE),
            result(ChatDisposition::ChatUnavailable)
        );
    }

    #[test]
    fn readmission_drops_queued_lines_and_keeps_the_limiter() {
        let (runtime, chat, first, second) = two_players(0);
        speak(&chat, &runtime, first, &say("hello"), BASE);
        chat.admit(second.1, "Bryn", BASE);
        assert!(chat.drain(second.1).is_empty());
        chat.forget(second.1);
        assert!(!chat.knows(second.1));
    }

    #[test]
    fn a_greeting_near_an_npc_is_answered_by_the_npc_to_everyone_in_range() {
        use crate::foundation::{MovementFacing, NpcPlacement, NpcPlacementTable, NpcPlacements};
        let (mut runtime, chat, first, second) = two_players(0);
        let spot = runtime
            .read_actor_position(first.0)
            .expect("position")
            .position();
        let table = NpcPlacementTable {
            npcs: vec![NpcPlacements {
                key: "oteryn:npc.alice".to_owned(),
                placements: vec![NpcPlacement {
                    floor: -i8::try_from(spot.floor).expect("floor"),
                    y: u16::try_from(spot.y).expect("y"),
                    x: u16::try_from(spot.x + 2).expect("x"),
                    direction: MovementFacing::South,
                }],
            }],
        };
        runtime.place_npcs(&table, |_| true, true).expect("placed");
        let book = NpcTalkBook::default().with(
            "oteryn:npc.alice",
            NpcTalkEntry::new("Alice", Some("Alice buys and sells goods.")),
        );
        chat.install_npc_talk(Arc::new(book));
        chat.set_npc_service(first.1);
        let said = |who, text: &str| speak(&chat, &runtime, who, &say(text), BASE);
        // A topic before a greeting is not answered.
        said(first, "trade");
        assert_eq!(texts(chat.drain(second.1)).len(), 1);
        chat.drain(first.1);
        said(first, "hello");
        let expected = vec![
            ("Aela".to_owned(), "hello".to_owned()),
            ("Alice".to_owned(), "Greetings, I am Alice.".to_owned()),
        ];
        assert_eq!(texts(chat.drain(first.1)), expected);
        assert_eq!(texts(chat.drain(second.1)), expected);
        said(first, "job");
        assert_eq!(
            texts(chat.drain(first.1)).last().map(|l| l.1.clone()),
            Some("Alice buys and sells goods.".to_owned())
        );
        said(first, "bye");
        assert_eq!(
            texts(chat.drain(second.1)).last().map(|l| l.1.clone()),
            Some("Farewell.".to_owned())
        );
    }

    #[test]
    fn local_say_delivers_muriels_complete_rune_reply_within_chat_limits() {
        use crate::foundation::{MovementFacing, NpcPlacement, NpcPlacementTable, NpcPlacements};
        const MURIEL: &str = "oteryn:npc.muriel";
        let catalogue = crate::content::NpcDataCatalogue::load(
            std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../content")),
            std::ffi::OsStr::new("world"),
            crate::content::npc_catalogue_preproduction_limits(),
        )
        .expect("NPC catalogue");
        let book =
            NpcTalkBook::from_model(&catalogue.service_model_for_project().expect("NPC model"));
        let (mut runtime, chat, first, second) = two_players(0);
        let spot = runtime
            .read_actor_position(first.0)
            .expect("position")
            .position();
        runtime
            .place_npcs(
                &NpcPlacementTable {
                    npcs: vec![NpcPlacements {
                        key: MURIEL.into(),
                        placements: vec![NpcPlacement {
                            floor: -i8::try_from(spot.floor).expect("floor"),
                            y: u16::try_from(spot.y).expect("y"),
                            x: u16::try_from(spot.x + 2).expect("x"),
                            direction: MovementFacing::South,
                        }],
                    }],
                },
                |_| true,
                true,
            )
            .expect("Muriel placed");
        chat.install_npc_talk(Arc::new(book));
        chat.set_npc_service(first.1);
        assert_eq!(
            speak(&chat, &runtime, first, &say("hi"), BASE),
            result(ChatDisposition::Ok)
        );
        chat.drain(first.1);
        chat.drain(second.1);
        assert_eq!(
            speak(&chat, &runtime, first, &say("runes"), BASE),
            result(ChatDisposition::Ok)
        );
        let heard = texts(chat.drain(first.1));
        assert_eq!(heard, texts(chat.drain(second.1)));
        let replies: Vec<_> = heard
            .iter()
            .filter(|(speaker, _)| speaker == "Muriel")
            .map(|(_, reply)| reply.as_str())
            .collect();
        let authored = include_str!("../../../npc/src/npc_talk/source_dialogue.json");
        let source: serde_json::Value = serde_json::from_str(authored).expect("source replies");
        let keyword = source[MURIEL]["keywords"]
            .as_array()
            .expect("keywords")
            .iter()
            .find(|row| row["key"] == "runes")
            .expect("runes");
        assert!(replies.len() > 1);
        assert!(replies.iter().all(|line| ChatText::parse(line).is_ok()));
        assert_eq!(
            replies.join(" "),
            keyword["reply"][0].as_str().expect("authored reply")
        );
    }

    #[test]
    fn quest_chat_greetings_use_the_same_source_state_as_npc_commands() {
        use crate::foundation::{MovementFacing, NpcPlacement, NpcPlacementTable, NpcPlacements};
        // Crystal201189f a_sleeping_dragon.lua:50-53 and jack_springer.lua:64-67;
        // canonical tracks are already present in the base QuestState catalogue.
        const DRAGON: &str = "oteryn:npc.a_sleeping_dragon";
        const DRAGON_LINE: &str = "oteryn:quest-progress/quest/u8_6/wrath_of_the_emperor/questline";
        const JACK: &str = "oteryn:npc.jack_springer";
        const JACK_LINE: &str = "oteryn:quest-progress/quest/u12_20/grave_danger/questline";
        let catalogue = crate::content::NpcDataCatalogue::load(
            std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../content")),
            std::ffi::OsStr::new("world"),
            crate::content::npc_catalogue_preproduction_limits(),
        )
        .expect("NPC catalogue");
        let book = Arc::new(NpcTalkBook::from_model(
            &catalogue.service_model_for_project().expect("NPC model"),
        ));
        for (key, track, value, expected) in [
            (DRAGON, DRAGON_LINE, Some(27), Some("ZzzzZzzZz...chrrr...")),
            (
                DRAGON,
                DRAGON_LINE,
                Some(26),
                Some("Greetings, {wayfarer}."),
            ),
            (
                JACK,
                JACK_LINE,
                Some(1),
                Some("Welcome, Aela! Is there anything to {report}?"),
            ),
            (
                JACK,
                JACK_LINE,
                Some(0),
                Some("Welcome, Aela! There is much we have to {discuss}."),
            ),
            (JACK, JACK_LINE, None, None),
        ] {
            let (mut runtime, chat, first, second) = two_players(0);
            let spot = runtime
                .read_actor_position(first.0)
                .expect("position")
                .position();
            runtime
                .place_npcs(
                    &NpcPlacementTable {
                        npcs: vec![NpcPlacements {
                            key: key.to_owned(),
                            placements: vec![NpcPlacement {
                                floor: -i8::try_from(spot.floor).expect("floor"),
                                y: u16::try_from(spot.y).expect("y"),
                                x: u16::try_from(spot.x + 2).expect("x"),
                                direction: MovementFacing::South,
                            }],
                        }],
                    },
                    |_| true,
                    true,
                )
                .expect("placed");
            chat.install_npc_talk(Arc::clone(&book));
            chat.set_npc_service(first.1);
            let tracks = value.map(|value| BTreeMap::from([(track.to_owned(), value)]));
            let outcome = chat_with_quest_greetings(
                &chat,
                &runtime,
                &ChannelSpellStates::default(),
                first,
                PremiumGate::CLOSED,
                &say("hi"),
                BASE,
                tracks.as_ref(),
                None,
                |_| None,
            );
            assert_eq!(outcome, result(ChatDisposition::Ok));
            let heard = texts(chat.drain(first.1));
            assert_eq!(heard, texts(chat.drain(second.1)));
            assert_eq!(heard.first().map(|(_, line)| line.as_str()), Some("hi"));
            assert_eq!(
                heard.get(1).map(|(_, line)| line.as_str()),
                expected,
                "NPC {key} at {value:?}"
            );
            assert_eq!(chat.engaged(first.1).is_some(), expected.is_some());
        }
    }
}

#[path = "guild_chat/public_channels.rs"]
pub(super) mod public_channels;

#[cfg(test)]
#[path = "guild_chat/private_channel.rs"]
mod private_channel;

#[cfg(test)]
#[path = "guild_chat/test_support.rs"]
pub(super) mod guild_test_support;
