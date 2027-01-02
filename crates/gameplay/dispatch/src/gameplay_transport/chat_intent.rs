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

use std::collections::BTreeMap;
#[cfg(test)]
#[allow(unused_imports)]
use std::sync::Arc;

#[cfg(test)]
#[allow(unused_imports)]
use oteryn_protocol_oteryn::chat::ChatLine;
#[cfg(test)]
use oteryn_protocol_oteryn::chat::{ChatDisposition, ChatSpeechMode};
use oteryn_protocol_oteryn::chat::{ChatIntent, ChatIntentResult};
use oteryn_protocol_oteryn::npc_service::NpcIntentDisposition;
#[cfg(test)]
use oteryn_simulation_determinism::SemanticTimeMicros;

#[cfg(test)]
#[allow(unused_imports)]
use super::chat_relay::ChatRelay;
#[cfg(test)]
use crate::chat::relay::RelayDestination;
#[cfg(test)]
#[allow(unused_imports)]
use crate::chat::relay::RelayLine;
#[cfg(test)]
use crate::chat::{ChatPosition, ChatText};
#[cfg(test)]
use crate::domain::character_name::CharacterName;
#[cfg(test)]
use crate::domain::premium::PremiumGate;
use crate::foundation::{ChannelRuntimeV1, ExactActorRef, GameSessionId};
#[cfg(test)]
use host::ChannelSpellStates;
use host::ComposedFreshAdmission;
#[cfg(test)]
use oteryn_gameplay_dispatch_core::gameplay_transport::npc_talk::NpcTalkBook;
#[cfg(test)]
#[allow(unused_imports)]
use oteryn_protocol_oteryn::chat::ChatRoomSet;

pub use oteryn_gameplay_dispatch_core::gameplay_transport::chat_intent::ChatRuntime;
#[cfg(test)]
use oteryn_gameplay_dispatch_core::gameplay_transport::chat_intent::result;
pub use oteryn_gameplay_dispatch_social::gameplay_transport::chat_intent::CHAT_REFRESH;
#[cfg(test)]
pub use oteryn_gameplay_dispatch_social::gameplay_transport::chat_intent::chat_in_channel;
#[cfg(test)]
use oteryn_gameplay_dispatch_social::gameplay_transport::chat_intent::chat_with_quest_greetings;

/// What a local line needs from the NPC talk.
impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) fn jimmy_remaining(&self, tracks: &BTreeMap<String, i64>) -> Option<usize> {
        host::jimmy_remaining(tracks)
    }

    pub(super) fn greet_jimmy(
        &self,
        runtime: &mut ChannelRuntimeV1,
        remaining: usize,
    ) -> Result<&'static str, NpcIntentDisposition> {
        host::greet_jimmy(self, runtime, remaining)
    }

    pub(super) async fn local_quest_greeting(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        command_id: u64,
        joined: u64,
        intent: oteryn_protocol_oteryn::npc_service::NpcTalkIntent,
    ) -> Result<Option<Vec<String>>, ()> {
        host::local_quest_greeting(self, actor, session, command_id, joined, intent).await
    }
}

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn persist_chat_mute(&self, session: GameSessionId) -> bool {
        self.owners.persist_chat_mute(session).await
    }

    pub(super) async fn chat_speak(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        command_id: u64,
        intent: &ChatIntent,
    ) -> ChatIntentResult {
        self.social()
            .chat_speak(actor, session, command_id, intent)
            .await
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
                let yells = chat.drain(near);
                assert!(matches!(yells.as_slice(), [ChatLine::Local {
                    mode: ChatSpeechMode::MonsterYell, text, ..
                }] if text == &voice.text));
                assert_eq!(chat.drain(far), yells);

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

    /// The held greeting is the whole point: the welcome must not be heard before the
    /// quest dialogue owner has chosen the first line.
    #[test]
    fn a_first_hi_waits_for_the_quest_dialogue_of_the_npc_that_wants_it() {
        use crate::foundation::{MovementFacing, NpcPlacement, NpcPlacementTable, NpcPlacements};
        use oteryn_gameplay_dispatch_social::gameplay_transport::chat_intent::QuestGreetingRequest;
        const NPC: &str = "oteryn:npc.jack_springer";
        let catalogue = crate::content::NpcDataCatalogue::load(
            std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../content")),
            std::ffi::OsStr::new("world"),
            crate::content::npc_catalogue_preproduction_limits(),
        )
        .expect("NPC catalogue");
        let book = Arc::new(NpcTalkBook::from_model(
            &catalogue.service_model_for_project().expect("NPC model"),
        ));
        for wanted in [true, false] {
            let (mut runtime, chat, first, second) = two_players(0);
            let spot = runtime
                .read_actor_position(first.0)
                .expect("position")
                .position();
            runtime
                .place_npcs(
                    &NpcPlacementTable {
                        npcs: vec![NpcPlacements {
                            key: NPC.to_owned(),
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
            let tracks = BTreeMap::from([(
                "oteryn:quest-progress/quest/u12_20/grave_danger/questline".to_owned(),
                1,
            )]);
            let mut request = QuestGreetingRequest {
                wanted: &|npc| wanted && npc == NPC,
                greeting: None,
            };
            let outcome = chat_with_quest_greetings(
                &chat,
                &runtime,
                &ChannelSpellStates::default(),
                first,
                PremiumGate::CLOSED,
                &say("hi"),
                BASE,
                Some(&tracks),
                Some(&mut request),
                |_| None,
            );
            assert_eq!(outcome, result(ChatDisposition::Ok));
            let heard = texts(chat.drain(first.1));
            assert_eq!(heard, texts(chat.drain(second.1)));
            assert_eq!(heard.first().map(|(_, line)| line.as_str()), Some("hi"));
            assert_eq!(heard.len() == 1, wanted);
            assert_eq!(request.greeting.is_some(), wanted);
            if let Some(held) = request.greeting {
                assert!(!held.ordinary.is_empty());
                assert_eq!(held.intent.text, "hi");
            }
            assert!(chat.engaged(first.1).is_some());
        }
    }

    mod npc_capacity_tests;
}

#[cfg(test)]
#[path = "guild_chat/private_channel.rs"]
mod private_channel;

#[cfg(test)]
#[path = "guild_chat/test_support.rs"]
pub(super) mod guild_test_support;
