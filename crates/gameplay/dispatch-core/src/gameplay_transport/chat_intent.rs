//! Core part of `gameplay_transport::chat_intent`, moved unchanged from `oteryn-gameplay-dispatch`.

pub mod cake_speech;
mod dismissal;
pub mod egress_acceptance;
pub mod host;
pub mod item_actions;
pub mod monster_speech;
pub mod mount_voices;
#[cfg(any(test, feature = "test-support"))]
pub mod private_channel;
pub mod private_echo;
pub mod public_channels;
pub mod relay_delivery;
pub mod sender_gate;
pub mod source_speech;

use super::chat_relay::ChatRelay;
use crate::chat::ChatEgress;
use crate::chat::ChatLimiter;
use crate::chat::ChatPosition;
use crate::chat::ChatRefusal;
use crate::chat::ChatText;
use crate::chat::SpeechMode;
use crate::chat::local_line;
use crate::chat::local_listeners;
use crate::chat::private_line;
use crate::chat::relay::RelayDestination;
use crate::chat::relay::RelayLine;
use crate::chat::room_line;
use crate::domain::character_name::CharacterName;
use crate::durability::character_authority::CharacterAuthorityError;
use crate::foundation::ChannelRuntimeV1;
use crate::foundation::ExactActorRef;
use crate::foundation::GameSessionId;
use crate::foundation::MovementFacing;
use crate::foundation::MovementLocalPosition;
use crate::gameplay_transport::AdmissionOwners;
use host::NpcTalkBook;
use oteryn_protocol_oteryn::chat::ChatDisposition;
use oteryn_protocol_oteryn::chat::ChatIntent;
use oteryn_protocol_oteryn::chat::ChatIntentResult;
use oteryn_protocol_oteryn::chat::ChatLine;
use oteryn_protocol_oteryn::chat::ChatRoom;
use oteryn_protocol_oteryn::chat::ChatRoomSet;
use oteryn_protocol_oteryn::chat::ChatSpeaker;
use oteryn_protocol_oteryn::chat::ChatSpeechMode;
use oteryn_protocol_oteryn::npc_service::MAX_OPEN_CONVERSATIONS_PER_NPC;
use oteryn_protocol_oteryn::npc_service::TALK_RANGE_TILES;
use oteryn_simulation_determinism::SemanticTimeMicros;
use std::collections::HashMap;
use std::num::NonZeroU64;
use std::ops::Deref;
use std::ops::DerefMut;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::OnceLock;
use std::sync::atomic::AtomicU64;
use std::sync::atomic::Ordering;

/// The way an NPC at `from` looks at a customer at `to`: a diagonal turns it north or south.
fn facing_towards(from: MovementLocalPosition, to: MovementLocalPosition) -> MovementFacing {
    let (dx, dy) = (to.x - from.x, to.y - from.y);
    if dx.abs() > dy.abs() {
        if dx > 0 {
            MovementFacing::East
        } else {
            MovementFacing::West
        }
    } else if dy < 0 {
        MovementFacing::North
    } else {
        MovementFacing::South
    }
}

/// The result of an intent that changes nothing.
pub const fn result(disposition: ChatDisposition) -> ChatIntentResult {
    ChatIntentResult {
        disposition,
        wait_seconds: 0,
    }
}

/// The single fresh-login notice survives snapshot resets of ordinary chat lines.
#[derive(Default)]
pub struct ChatSessionEgress {
    queue: ChatEgress,
    relocation_notice: Option<ChatLine>,
}

impl ChatSessionEgress {
    pub fn peek(&self) -> Option<&ChatLine> {
        self.relocation_notice
            .as_ref()
            .or_else(|| self.queue.peek())
    }

    fn next_for_write(&mut self) -> Option<ChatLine> {
        self.relocation_notice
            .take()
            .or_else(|| self.queue.next_for_write())
    }
}

impl Deref for ChatSessionEgress {
    type Target = ChatEgress;

    fn deref(&self) -> &Self::Target {
        &self.queue
    }
}

impl DerefMut for ChatSessionEgress {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.queue
    }
}

pub struct ChatSession {
    pub pending_greeting: Option<PendingLocalGreeting>,
    last_mount_voice: Option<u64>,
    pub mount_sounds: bool,
    pub name: String,
    /// The session's CharacterId, the key of the private lines it receives; `None` receives none.
    pub character: Option<[u8; 16]>,
    pub limiter: ChatLimiter,
    pub saved_mute_deadline: Option<u64>,
    /// The Character's level, read at admission, for a speaker without cast facts.
    pub level: u32,
    /// The rooms the session has open, and the set its client was last told.
    pub rooms: ChatRoomSet,
    rooms_shown: ChatRoomSet,
    pub egress: ChatSessionEgress,
    relay_wake: Arc<tokio::sync::Notify>,
    /// The NPC this session is in conversation with (NPC-TALK-1).
    pub engaged: Option<ExactActorRef>,
    /// When the session joined its NPC's customer queue: the newest customer has the highest
    /// (NPC-TALK-2, NPC-BEHAVIOUR-0 §7).
    pub joined: u64,
    dismissal: Option<(u64, tokio::time::Instant)>,
    /// The walk-away lines of the conversations moves closed, oldest first, for the next domain 7
    /// payload.
    walked_away: Vec<String>,
    /// The session selected capability 3: NPCs answer its `say` (NPC-CMD-1a).
    pub npc_service: bool,
    pub female_npc_speaker: bool,
    /// Historical local rule fixture; production capability80 uses private_world.
    #[cfg(any(test, feature = "test-support"))]
    channels: private_channel::PrivateChannels,
    pub public_rooms: public_channels::PublicRoomState,
    /// Capability 493: the echoes of its own accepted private lines, oldest first.
    echoes: std::collections::VecDeque<oteryn_protocol_oteryn::chat::line_extended::PrivateEcho>,
}

/// The chat state of the admitted sessions of one Channel. The lock is never held across an
/// await and is always taken after the runtime and spell-state locks.
#[derive(Default)]
pub struct ChatRuntime {
    pub sessions: Arc<Mutex<HashMap<GameSessionId, ChatSession>>>,
    pending_relocation_notices: Mutex<HashMap<GameSessionId, &'static str>>,
    pub guild: super::guild_chat::GuildChatRuntime,
    pub party: super::guild_chat::GuildChatRuntime,
    pub typing: super::player_typing::TypingRuntime,
    pub vip: super::vip_presence::VipPresenceRuntime,
    pub private_world: super::private_channel_world::PrivateChannelRuntime,
    /// What the NPCs of the Channel say; unset until the boot wiring installs it.
    pub npc_talk: OnceLock<Arc<NpcTalkBook>>,
    /// The World relay; unset on a node without one, which refuses room and private lines.
    pub relay: OnceLock<Arc<ChatRelay>>,
    /// The last customer queue position handed out.
    pub joins: AtomicU64,
}

/// A leaf publisher for committed feedback to sessions owned by this chat runtime.
#[derive(Debug)]
pub struct ChatFeedback(pub std::sync::Weak<Mutex<HashMap<GameSessionId, ChatSession>>>);

impl ChatFeedback {
    pub fn push(&self, session: GameSessionId, text: &str) {
        if let Some(sessions) = self.0.upgrade() {
            push_system_feedback(&sessions, session, text);
        }
    }
}

fn push_system_feedback(
    sessions: &Mutex<HashMap<GameSessionId, ChatSession>>,
    session: GameSessionId,
    text: &str,
) {
    if let Ok(mut sessions) = sessions.lock()
        && let Some(entry) = sessions.get_mut(&session)
    {
        entry.egress.push(ChatLine::System { text: text.into() });
    }
}

impl ChatRuntime {
    /// Actual House handoff keeps the existing mute/rate owner. A new
    /// destination must not overwrite another session's independently held data.
    pub fn house_transfer_ready(&self, source: GameSessionId, destination: GameSessionId) -> bool {
        source != destination
            && self.sessions.lock().is_ok_and(|sessions| {
                !sessions.contains_key(&source) || !sessions.contains_key(&destination)
            })
    }

    pub fn transfer_house_session(
        &self,
        source: GameSessionId,
        destination: GameSessionId,
        character: [u8; 16],
    ) -> bool {
        if !self.house_transfer_ready(source, destination) {
            return false;
        }
        {
            let Ok(sessions) = self.sessions.lock() else {
                return false;
            };
            if [source, destination].iter().any(|session| {
                sessions
                    .get(session)
                    .and_then(|state| state.character)
                    .is_some_and(|held| held != character)
            }) {
                return false;
            }
        }
        // Contextual memberships and NPC windows close through their existing
        // owners. They are not current scope permissions to carry to a successor.
        self.guild.forget(source);
        self.party.forget(source);
        self.typing.forget(source);
        self.vip.forget(source);
        self.private_world.forget(source);
        #[cfg(any(test, feature = "test-support"))]
        self.forget_private_channels(source);
        let Ok(mut sessions) = self.sessions.lock() else {
            return false;
        };
        if sessions.contains_key(&source) && sessions.contains_key(&destination) {
            return false;
        }
        if let Some(mut held) = sessions.remove(&source) {
            held.egress = ChatSessionEgress::default();
            held.echoes.clear();
            held.engaged = None;
            held.joined = 0;
            held.walked_away.clear();
            held.npc_service = false;
            #[cfg(any(test, feature = "test-support"))]
            {
                held.channels = private_channel::PrivateChannels::default();
            }
            held.public_rooms = public_channels::PublicRoomState::default();
            held.rooms_shown = ChatRoomSet::default();
            sessions.insert(destination, held);
        }
        true
    }

    /// [`Self::admit_as`] for a session that receives no private line.
    #[cfg(any(test, feature = "test-support"))]
    pub fn admit(&self, session: GameSessionId, name: &str, now: SemanticTimeMicros) {
        self.admit_as(session, name, None, now);
    }

    /// Admission, reconnect or transfer of `session` playing `character`: keeps its limiter (a
    /// mute survives a reconnect) and its open rooms, drops undelivered lines (a replacement
    /// snapshot drops lines, never replays).
    #[cfg(any(test, feature = "test-support"))]
    pub fn admit_as(
        &self,
        session: GameSessionId,
        name: &str,
        character: Option<[u8; 16]>,
        now: SemanticTimeMicros,
    ) {
        self.admit_limiter(session, name, character, ChatLimiter::new(now));
    }

    pub fn admit_limiter(
        &self,
        session: GameSessionId,
        name: &str,
        character: Option<[u8; 16]>,
        limiter: ChatLimiter,
    ) {
        self.guild.forget(session);
        self.party.forget(session);
        // Typing admission owns its generation-aware reset after this generic chat snapshot.
        self.vip.forget(session);
        self.private_world.forget(session);
        if let Ok(mut sessions) = self.sessions.lock() {
            let entry = sessions.entry(session).or_insert_with(|| ChatSession {
                pending_greeting: None,
                last_mount_voice: None,
                mount_sounds: false,
                name: name.to_owned(),
                character,
                saved_mute_deadline: limiter.mute_deadline(),
                limiter,
                level: 1,
                rooms: ChatRoomSet::default(),
                rooms_shown: ChatRoomSet::default(),
                egress: ChatSessionEgress::default(),
                relay_wake: Arc::new(tokio::sync::Notify::new()),
                engaged: None,
                joined: 0,
                dismissal: None,
                walked_away: Vec::new(),
                npc_service: false,
                female_npc_speaker: false,
                #[cfg(any(test, feature = "test-support"))]
                channels: private_channel::PrivateChannels::default(),
                public_rooms: public_channels::PublicRoomState::default(),
                echoes: std::collections::VecDeque::new(),
            });
            entry.name = name.to_owned();
            entry.mount_sounds = false;
            entry.character = character;
            entry.female_npc_speaker = false;
            entry.egress.clear();
            entry.echoes.clear();
            entry.engaged = None;
            entry.walked_away.clear();
            entry.npc_service = false;
            self.admit_relocation_notice(session, entry);
        }
    }

    pub fn stage_relocation_notice(&self, session: GameSessionId, text: &'static str) {
        if let Ok(mut pending) = self.pending_relocation_notices.lock() {
            pending.insert(session, text);
        }
    }

    fn admit_relocation_notice(&self, session: GameSessionId, entry: &mut ChatSession) {
        if let Ok(mut pending) = self.pending_relocation_notices.lock()
            && let Some(text) = pending.remove(&session)
        {
            entry.egress.relocation_notice = Some(ChatLine::Private {
                speaker_name: "Game".into(),
                text: text.into(),
            });
        }
    }

    pub fn push_party_spell_feedback(&self, session: GameSessionId, text: &str) {
        push_system_feedback(&self.sessions, session, text);
    }

    pub fn feedback(&self) -> ChatFeedback {
        ChatFeedback(Arc::downgrade(&self.sessions))
    }

    /// A local Game feedback line, subject to the ordinary CHAT egress bound.
    pub fn push_system_feedback(&self, session: GameSessionId, text: &str) {
        push_system_feedback(&self.sessions, session, text);
    }

    pub fn push_quest_feedback(&self, session: GameSessionId, text: &str) {
        self.push_party_spell_feedback(session, text);
    }

    /// Installs the World relay once; a second install is ignored.
    pub fn install_relay(&self, relay: Arc<ChatRelay>) {
        let _ = self.relay.set(relay);
    }

    /// The World relay, once installed.
    pub fn relay(&self) -> Option<&ChatRelay> {
        self.relay.get().map(AsRef::as_ref)
    }

    fn relay_ready(&self) -> bool {
        self.relay().is_some_and(ChatRelay::is_ready)
    }

    /// The open rooms of `session`, which its client is now shown (a snapshot).
    pub fn show_rooms(&self, session: GameSessionId) -> ChatRoomSet {
        let Ok(mut sessions) = self.sessions.lock() else {
            return ChatRoomSet::default();
        };
        let Some(entry) = sessions.get_mut(&session) else {
            return ChatRoomSet::default();
        };
        entry.rooms_shown = entry.rooms;
        entry.rooms
    }

    /// The open rooms of `session` when they differ from what its client was last shown; the
    /// client is shown them from now on (a domain 12 delta type 2).
    pub fn take_rooms_change(&self, session: GameSessionId) -> Option<ChatRoomSet> {
        let mut sessions = self.sessions.lock().ok()?;
        let entry = sessions.get_mut(&session)?;
        (entry.rooms != entry.rooms_shown).then(|| {
            entry.rooms_shown = entry.rooms;
            entry.rooms
        })
    }

    /// Opens or closes `room` for `session`: no Channel state, no line. Closing a room that is
    /// not open is `OK`; without a configured relay no room can be opened.
    pub fn set_room(&self, session: GameSessionId, room: ChatRoom, open: bool) -> ChatIntentResult {
        if open && self.relay().is_none() {
            return result(ChatDisposition::ChatUnavailable);
        }
        let Ok(mut sessions) = self.sessions.lock() else {
            return result(ChatDisposition::ChatUnavailable);
        };
        let Some(entry) = sessions.get_mut(&session) else {
            return result(ChatDisposition::ChatUnavailable);
        };
        if open && !entry.public_rooms.can_join(room) {
            return result(ChatDisposition::NotAllowed);
        }
        if open {
            entry.rooms.insert(room);
        } else {
            entry.rooms.remove(room);
        }
        result(ChatDisposition::Ok)
    }

    /// Delivers one line received from the World relay to the sessions of this node it is for:
    /// a private line to the session playing its recipient, a room line to every session that
    /// has the room open. Nothing is written or logged.
    pub fn deliver(&self, line: &RelayLine) {
        self.deliver_relay(line);
    }

    pub fn relay_wake(&self, session: GameSessionId) -> Option<Arc<tokio::sync::Notify>> {
        let sessions = self.sessions.lock().ok()?;
        Some(Arc::clone(&sessions.get(&session)?.relay_wake))
    }

    /// Installs the NPC talk of the Channel once; a second install is ignored.
    pub fn install_npc_talk(&self, book: Arc<NpcTalkBook>) {
        let _ = self.npc_talk.set(book);
    }

    /// What the NPCs of the Channel say, once installed.
    pub fn npc_talk(&self) -> Option<&NpcTalkBook> {
        self.npc_talk.get().map(AsRef::as_ref)
    }

    /// The admitted character name; NPC placeholders never read a name from input text.
    pub fn speaker_name(&self, session: GameSessionId) -> Option<String> {
        self.sessions
            .lock()
            .ok()?
            .get(&session)
            .map(|entry| entry.name.clone())
    }

    /// Records the level `session`'s Character had at admission.
    pub fn admit_level(&self, session: GameSessionId, level: u32) {
        if let Ok(mut sessions) = self.sessions.lock()
            && let Some(entry) = sessions.get_mut(&session)
        {
            entry.level = level;
        }
    }

    /// The level `session`'s Character had at admission; 1 for an unknown session.
    pub fn level(&self, session: GameSessionId) -> u32 {
        self.sessions
            .lock()
            .ok()
            .and_then(|sessions| sessions.get(&session).map(|entry| entry.level))
            .unwrap_or(1)
    }

    pub fn knows(&self, session: GameSessionId) -> bool {
        self.sessions
            .lock()
            .is_ok_and(|sessions| sessions.contains_key(&session))
    }

    /// A reconnect of a known session: drops undelivered lines, keeps the name and limiter.
    pub fn retain_local_greeting(&self, session: GameSessionId, command: u64, lines: Vec<String>) {
        if let Ok(mut sessions) = self.sessions.lock()
            && let Some(entry) = sessions.get_mut(&session)
            && let Some(pending) = &mut entry.pending_greeting
            && pending.command == command
        {
            pending.committed = lines
                .into_iter()
                .map(|line| {
                    oteryn_gameplay_npc::quest_greetings::render_player_name(&line, &entry.name)
                })
                .collect();
        }
    }

    pub fn refresh(&self, session: GameSessionId) {
        self.guild.forget(session);
        self.party.forget(session);
        self.vip.forget(session);
        self.private_world.forget(session);
        if let Ok(mut sessions) = self.sessions.lock()
            && let Some(entry) = sessions.get_mut(&session)
        {
            entry.egress.clear();
            entry.echoes.clear();
            entry.engaged = None;
            entry.walked_away.clear();
            entry.npc_service = false;
            self.admit_relocation_notice(session, entry);
            if let Some(pending) = entry.pending_greeting.take() {
                deliver_npc_lines(
                    &mut sessions,
                    pending.speaker,
                    &pending.npc_name,
                    pending.position,
                    &[(session, pending.position)],
                    pending.committed,
                );
            }
        }
    }

    /// `session` selected capability 3 (admission, reconnect or transfer): NPCs answer its
    /// `say`, and it starts without a conversation, as its domain 7 snapshot is empty.
    pub fn set_npc_service(&self, session: GameSessionId) {
        if let Ok(mut sessions) = self.sessions.lock()
            && let Some(entry) = sessions.get_mut(&session)
        {
            entry.npc_service = true;
            entry.engaged = None;
            entry.walked_away.clear();
        }
    }

    pub fn set_female_npc_speaker(&self, session: GameSessionId, female: bool) {
        if let Ok(mut sessions) = self.sessions.lock()
            && let Some(entry) = sessions.get_mut(&session)
        {
            entry.female_npc_speaker = female;
        }
    }

    pub fn female_npc_speaker(&self, session: GameSessionId) -> bool {
        self.sessions.lock().ok().is_some_and(|sessions| {
            sessions
                .get(&session)
                .is_some_and(|entry| entry.female_npc_speaker)
        })
    }

    /// The actual chat owner's engagement generation. Display-only binding data; this does
    /// not qualify a session, current NPC, range, Content or durable mutation authority.
    pub fn npc_conversation_generation(&self, session: GameSessionId) -> Option<u64> {
        self.sessions
            .lock()
            .ok()?
            .get(&session)
            .map(|entry| entry.joined)
            .filter(|joined| *joined != 0)
    }

    /// The NPC `session` is in conversation with.
    pub fn engaged(&self, session: GameSessionId) -> Option<ExactActorRef> {
        self.sessions
            .lock()
            .ok()
            .and_then(|sessions| sessions.get(&session).and_then(ChatSession::focus))
    }

    /// Ends the conversation of `session` when it is held with `npc`.
    pub fn end_engagement(&self, session: GameSessionId, npc: ExactActorRef) -> bool {
        let Ok(mut sessions) = self.sessions.lock() else {
            return false;
        };
        match sessions.get_mut(&session) {
            Some(entry) if entry.focus() == Some(npc) => {
                entry.engaged = None;
                true
            }
            _ => false,
        }
    }

    /// Runs `step` on the conversation of `session`. A step that opens a conversation with an NPC
    /// that already has `NPC0-RL-05` customers is undone: `None`, as for an unknown session.
    pub fn converse<R>(
        &self,
        session: GameSessionId,
        step: impl FnOnce(&mut Option<ExactActorRef>) -> R,
    ) -> Option<R> {
        let mut sessions = self.sessions.lock().ok()?;
        let entry = sessions.get_mut(&session)?;
        entry.engaged = entry.focus();
        let prior = entry.engaged;
        let result = step(&mut entry.engaged);
        if let Some(npc) = entry.engaged
            && prior != Some(npc)
        {
            if crowded(&sessions, session, npc) {
                sessions.get_mut(&session)?.engaged = prior;
                return None;
            }
            sessions.get_mut(&session)?.joined = self.next_join();
        }
        Some(result)
    }

    fn next_join(&self) -> u64 {
        self.joins.fetch_add(1, Ordering::Relaxed) + 1
    }

    /// The newest customer of `npc`, the tail of its queue: the one the NPC faces
    /// (NPC-BEHAVIOUR-0 §7).
    pub fn newest_customer(&self, npc: ExactActorRef) -> Option<GameSessionId> {
        let sessions = self.sessions.lock().ok()?;
        sessions
            .iter()
            .filter(|(_, entry)| entry.focus() == Some(npc))
            .max_by_key(|(_, entry)| entry.joined)
            .map(|(session, _)| *session)
    }

    /// Turns the NPC towards `session` when that is its newest customer (NPC-BEHAVIOUR-0 §7).
    /// Cosmetic: a house hireling or a stale position leaves the NPC as it stands.
    pub fn face_newest_customer(&self, runtime: &mut ChannelRuntimeV1, session: GameSessionId) {
        let Some(npc) = self.engaged(session) else {
            return;
        };
        if self.newest_customer(npc) != Some(session) {
            return;
        }
        let Ok(Some((_, customer))) = runtime.positioned_player_for_session(session) else {
            return;
        };
        let mut positions = runtime.borrow_movement_position();
        let Ok(standing) = positions.read(npc) else {
            return;
        };
        let facing = facing_towards(standing.position(), customer.position());
        if standing.facing() != Some(facing) {
            let _ = positions.commit_turn(standing, facing);
        }
    }

    /// Reads the actual customer queue while `consume` runs synchronously. `None` means
    /// the owner lock is unavailable, including poison; it never means an empty queue.
    /// Call under the existing runtime → spell → chat lock order, without awaiting or
    /// re-entering ChatRuntime. This observation alone grants no walking authority.
    pub fn with_npc_customer_state<R>(
        &self,
        npc: ExactActorRef,
        consume: impl FnOnce(bool) -> R,
    ) -> Option<R> {
        let sessions = self.sessions.lock().ok()?;
        Some(consume(
            sessions.values().any(|entry| entry.focus() == Some(npc)),
        ))
    }

    /// Reconcile every customer after the NPC owner commits a relocation.
    pub fn close_relocated_npc(&self, runtime: &ChannelRuntimeV1, npc: ExactActorRef) {
        let customers = self
            .sessions
            .lock()
            .ok()
            .map(|sessions| {
                sessions
                    .iter()
                    .filter(|(_, entry)| entry.focus() == Some(npc))
                    .map(|(session, _)| *session)
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        for session in customers {
            self.close_out_of_range(runtime, session);
        }
    }

    /// The range check after a committed move or relocation of the customer `session`
    /// (NPC-BEHAVIOUR-0 §7, `NPC0-RL-07`): a conversation whose NPC is gone, on another floor or
    /// more than [`TALK_RANGE_TILES`] tiles away closes, and the NPC's walk-away line waits for
    /// the session's next domain 7 payload. Whether it closed.
    pub fn close_out_of_range(&self, runtime: &ChannelRuntimeV1, session: GameSessionId) -> bool {
        let Some(npc) = self.engaged(session) else {
            return false;
        };
        let house = runtime.house_player_for_session(session).ok().flatten();
        let customer = runtime
            .positioned_player_for_session(session)
            .ok()
            .flatten()
            .map(|(_, snapshot)| snapshot.position())
            .or_else(|| {
                house
                    .as_ref()
                    .map(|(_, state)| crate::foundation::MovementLocalPosition {
                        x: state.position.x,
                        y: state.position.y,
                        floor: state.position.floor,
                    })
            });
        let visible = runtime.visible_players_and_npcs();
        let placed = if let Some((observer, _)) = &house {
            runtime
                .house_hireling_entities(*observer, session)
                .ok()
                .and_then(|entries| {
                    entries
                        .into_iter()
                        .find(|entry| entry.actor == npc)
                        .map(|entry| entry.position)
                })
        } else {
            visible
                .npcs
                .iter()
                .find(|placed| placed.actor == npc)
                .map(|entry| entry.position)
        };
        let near = customer.zip(placed).is_some_and(|(at, placed)| {
            at.floor == placed.floor
                && at.x.abs_diff(placed.x) <= TALK_RANGE_TILES
                && at.y.abs_diff(placed.y) <= TALK_RANGE_TILES
        });
        if near {
            return false;
        }
        let line = self.npc_talk().and_then(|book| {
            runtime
                .npc_key(npc)
                .or_else(|| {
                    house.as_ref().and_then(|(observer, _)| {
                        runtime.house_hireling_key(*observer, session, npc)
                    })
                })
                .and_then(|key| {
                    book.get(key).map(|entry| {
                        oteryn_gameplay_npc::quest_greetings::walkaway(key)
                            .unwrap_or(entry.walkaway())
                            .to_owned()
                    })
                })
        });
        let Ok(mut sessions) = self.sessions.lock() else {
            return false;
        };
        match sessions.get_mut(&session) {
            Some(entry) if entry.focus() == Some(npc) => {
                entry.engaged = None;
                if let Some(line) = line.filter(|line| !line.is_empty()) {
                    let rendered = oteryn_gameplay_npc::quest_greetings::render_player_name(
                        &line,
                        &entry.name,
                    );
                    entry.walked_away.push(rendered);
                }
                true
            }
            _ => false,
        }
    }

    /// A walk-away line of an earlier conversation, pending as a close would leave it.
    #[cfg(any(test, feature = "test-support"))]
    pub fn push_walked_away(&self, session: GameSessionId, line: &str) {
        if let Ok(mut sessions) = self.sessions.lock()
            && let Some(entry) = sessions.get_mut(&session)
        {
            entry.walked_away.push(line.to_owned());
        }
    }

    /// The walk-away lines of the conversations moves closed since the last payload, once.
    pub fn take_walked_away(&self, session: GameSessionId) -> Vec<String> {
        self.sessions
            .lock()
            .ok()
            .and_then(|mut sessions| {
                sessions
                    .get_mut(&session)
                    .map(|entry| std::mem::take(&mut entry.walked_away))
            })
            .unwrap_or_default()
    }

    pub fn forget(&self, session: GameSessionId) {
        self.guild.forget(session);
        self.party.forget(session);
        self.typing.forget(session);
        self.vip.forget(session);
        self.private_world.forget(session);
        #[cfg(any(test, feature = "test-support"))]
        self.forget_private_channels(session);
        if let Ok(mut sessions) = self.sessions.lock() {
            sessions.remove(&session);
        }
        if let Ok(mut pending) = self.pending_relocation_notices.lock() {
            pending.remove(&session);
        }
    }

    /// The next undelivered line of `session`, oldest first. It counts against the undelivered
    /// bound until [`Self::delivered`].
    pub fn next_line(
        &self,
        session: GameSessionId,
        system_messages: bool,
        candidate: Option<&ChatLine>,
    ) -> Option<ChatLine> {
        let mut sessions = self.sessions.lock().ok()?;
        let egress = &mut sessions.get_mut(&session)?.egress;
        // Another reader may have taken the candidate after the caller classified it.
        if candidate.is_some_and(|line| egress.peek() != Some(line)) {
            return None;
        }
        match egress.next_for_write()? {
            ChatLine::System { text } if !system_messages => Some(ChatLine::Private {
                speaker_name: "Game".into(),
                text,
            }),
            line => Some(line),
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn next(&self, session: GameSessionId) -> Option<ChatLine> {
        self.next_line(session, false, None)
    }

    /// Every undelivered line of `session`, oldest first, as if each were written at once.
    #[cfg(any(test, feature = "test-support"))]
    pub fn drain(&self, session: GameSessionId) -> Vec<ChatLine> {
        let mut lines = Vec::new();
        while let Some(line) = self.next(session) {
            self.delivered(session);
            lines.push(line);
        }
        lines
    }

    /// The line last returned by [`Self::next_line`] reached the client: it no longer counts against
    /// the session's undelivered bound.
    pub fn delivered(&self, session: GameSessionId) {
        if let Ok(mut sessions) = self.sessions.lock()
            && let Some(entry) = sessions.get_mut(&session)
        {
            entry.egress.delivered();
        }
    }

    /// The answer of a cast by a muted `session` (CHAT-0 §6: a muted character cannot cast any
    /// spell; the existing rejected disposition, no new one). `None` when the cast may go on.
    pub fn muted_cast(
        &self,
        session: GameSessionId,
        now: SemanticTimeMicros,
    ) -> Option<host::SpellCastOutcome> {
        self.is_muted(session, now)
            .then(host::SpellCastOutcome::rejected)
    }

    /// The gate in front of the Channel lock (CHAT-0 §6): a line of a muted session or beyond its
    /// bucket (a yell included), a yell in its cooldown and a yell repeated soon after an
    /// under-level refusal (which takes its line) are refused here, before the runtime lock and
    /// the entity clone, so a flood costs the Channel only this map lookup. A private or room line
    /// is gated here too ([`Self::pre_gate_relay`]), and opening or closing a room is answered here
    /// outright. `None` lets the intent go on.
    pub fn pre_gate(
        &self,
        session: GameSessionId,
        intent: &ChatIntent,
        now: SemanticTimeMicros,
    ) -> Option<ChatIntentResult> {
        self.sender_gate(session, intent, now)
    }

    /// The name of a session about to send a relay line, after recording its recipient
    /// (`CHAT0-RL-05`) or claiming the Advertising interval; a refusal when it cannot send.
    pub fn relay_sender(
        &self,
        session: GameSessionId,
        room: Option<ChatRoom>,
        recipient: Option<[u8; 16]>,
        visible_to_sender: bool,
        now: SemanticTimeMicros,
    ) -> Result<CharacterName, ChatIntentResult> {
        let unavailable = result(ChatDisposition::ChatUnavailable);
        let mut sessions = self.sessions.lock().map_err(|_| unavailable)?;
        let entry = sessions.get_mut(&session).ok_or(unavailable)?;
        let name = CharacterName::parse(&entry.name).map_err(|_| unavailable)?;
        if let Some(recipient) = recipient {
            if entry.character == Some(recipient) {
                return Err(result(ChatDisposition::Rejected));
            }
            if visible_to_sender {
                entry.limiter.admit_recipient(recipient, now)
            } else {
                // A hidden Tell shares the normal delivery limit without leaving a
                // recipient entry or a mute that would distinguish it from an offline Tell.
                entry.limiter.clone().admit_recipient(recipient, now)
            }
            .map_err(refusal)?;
        }
        if room == Some(ChatRoom::Advertising) {
            entry.limiter.claim_advertising(now).map_err(refusal)?;
        }
        Ok(name)
    }

    #[cfg(any(test, feature = "test-support"))]
    #[allow(
        dead_code,
        reason = "the PostgreSQL Tell case is mounted in one test shard"
    )]
    pub fn seed_tell_recipient_limit(
        &self,
        session: GameSessionId,
        now: SemanticTimeMicros,
    ) -> bool {
        let Ok(mut sessions) = self.sessions.lock() else {
            return false;
        };
        let Some(entry) = sessions.get_mut(&session) else {
            return false;
        };
        entry.limiter = ChatLimiter::new(now);
        (0..20).all(|recipient| entry.limiter.admit_recipient([recipient; 16], now).is_ok())
    }

    /// Remaining automatic mute, without admitting a line or consuming its bucket.
    pub fn active_mute_wait(&self, session: GameSessionId, now: SemanticTimeMicros) -> Option<u32> {
        self.sessions
            .lock()
            .ok()?
            .get(&session)?
            .limiter
            .mute_wait_seconds(now)
    }

    /// Whether `session` is muted at `now`.
    fn is_muted(&self, session: GameSessionId, now: SemanticTimeMicros) -> bool {
        self.sessions
            .lock()
            .ok()
            .and_then(|sessions| sessions.get(&session).map(|s| s.limiter.is_muted(now)))
            .unwrap_or(false)
    }
}

pub fn speech_mode(mode: ChatSpeechMode) -> Option<SpeechMode> {
    Some(match mode {
        ChatSpeechMode::Say => SpeechMode::Say,
        ChatSpeechMode::Whisper => SpeechMode::Whisper,
        ChatSpeechMode::Yell => SpeechMode::Yell,
        ChatSpeechMode::MonsterSay | ChatSpeechMode::MonsterYell => return None,
    })
}

pub fn refusal(refusal: ChatRefusal) -> ChatIntentResult {
    match refusal {
        ChatRefusal::Muted { seconds } => ChatIntentResult {
            disposition: ChatDisposition::Muted,
            wait_seconds: seconds,
        },
        ChatRefusal::Exhausted { seconds } => ChatIntentResult {
            disposition: ChatDisposition::Exhausted,
            wait_seconds: seconds,
        },
        ChatRefusal::LevelTooLow => result(ChatDisposition::LevelTooLow),
    }
}

/// Whether `npc` already has `NPC0-RL-05` customers other than `session`.
pub fn crowded(
    sessions: &HashMap<GameSessionId, ChatSession>,
    session: GameSessionId,
    npc: ExactActorRef,
) -> bool {
    let others = sessions
        .iter()
        .filter(|(id, entry)| **id != session && entry.focus() == Some(npc))
        .count();
    others >= MAX_OPEN_CONVERSATIONS_PER_NPC as usize
}

/// Keep authored replies within the same scalar and UTF-8 bounds as player chat.
fn npc_chat_chunks(mut remaining: &str) -> impl Iterator<Item = &str> {
    use crate::durability::chat_text::TEXT_MAX_CHARS;

    std::iter::from_fn(move || {
        remaining = remaining.trim_start();
        if remaining.is_empty() {
            return None;
        }
        let split_at = remaining.char_indices().nth(TEXT_MAX_CHARS).map_or(
            remaining.len(),
            |(limit, next)| {
                if next.is_whitespace() {
                    limit
                } else {
                    remaining[..limit]
                        .rfind(char::is_whitespace)
                        .unwrap_or(limit)
                }
            },
        );
        let (chunk, tail) = remaining.split_at(split_at);
        remaining = tail;
        Some(chunk)
    })
}

pub struct PendingLocalGreeting {
    pub command: u64,
    pub speaker: ChatSpeaker,
    pub npc_name: String,
    pub position: ChatPosition,
    pub committed: Vec<String>,
}

pub fn positioned_listeners(
    runtime: &ChannelRuntimeV1,
    sessions: &HashMap<GameSessionId, ChatSession>,
) -> Vec<(GameSessionId, ChatPosition)> {
    let places = runtime.positioned_players_by_session().unwrap_or_default();
    sessions
        .keys()
        .filter_map(|listener| {
            let position = places.get(listener)?.position();
            Some((
                *listener,
                ChatPosition {
                    x: position.x,
                    y: position.y,
                    floor: u8::try_from(position.floor).ok()?,
                },
            ))
        })
        .collect()
}

pub fn deliver_npc_lines(
    sessions: &mut HashMap<GameSessionId, ChatSession>,
    npc_speaker: ChatSpeaker,
    npc_name: &str,
    position: ChatPosition,
    listeners: &[(GameSessionId, ChatPosition)],
    lines: impl IntoIterator<Item = String>,
) {
    for rendered in lines {
        for chunk in npc_chat_chunks(&rendered) {
            let Ok(line) = ChatText::parse(chunk) else {
                continue;
            };
            for (listener, heard) in
                local_listeners(SpeechMode::Say, position, listeners.iter().copied())
            {
                if let Some(entry_of) = sessions.get_mut(&listener) {
                    entry_of.egress.push(local_line(
                        npc_speaker,
                        npc_name,
                        SpeechMode::Say,
                        &line,
                        position,
                        heard,
                    ));
                }
            }
        }
    }
}

impl AdmissionOwners<'_, '_, '_> {
    /// Settles any new offence while the Character's lease is still held.
    pub async fn persist_chat_mute(&self, session: GameSessionId) -> bool {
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
                    // The write stores this whole snapshot, so a cancelled statement is
                    // repeated with the same values, as a holder that was not ready.
                    .map_err(super::command_write::repeat_cancelled_read)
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
    pub async fn chat_speaker_name(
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
    pub async fn chat_speaker_name_with_budget(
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
    pub async fn chat_open(&self, session: GameSessionId) -> ChatRoomSet {
        if self.states.chat.knows(session) {
            self.states.chat.refresh(session);
        } else {
            let _ = self.ensure_chat_open(session).await;
        }
        self.states.chat.show_rooms(session)
    }

    pub async fn ensure_chat_open(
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
}
