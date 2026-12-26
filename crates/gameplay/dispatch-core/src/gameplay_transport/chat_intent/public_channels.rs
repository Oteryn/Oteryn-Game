//! Core part of `gameplay_transport::chat_intent::public_channels`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::host::AdmittedSession;
use super::*;
use oteryn_gameplay_social_rules::public_channels::PublicChatFacts;
use oteryn_gameplay_social_rules::public_channels::PublicRoom;
use oteryn_protocol_oteryn::chat::public_channels::CAPABILITY_CHAT_PUBLIC_CHANNELS_V1;

#[derive(Default)]
pub struct PublicRoomState {
    pub admitted: Option<AdmittedSession>,
    pub known: bool,
    pub selected: bool,
    pub facts: Option<PublicChatFacts>,
    rook_ready_at: Option<SemanticTimeMicros>,
}

pub fn room_rule(room: ChatRoom) -> PublicRoom {
    match room {
        ChatRoom::World => PublicRoom::World,
        ChatRoom::English => PublicRoom::English,
        ChatRoom::Help => PublicRoom::Help,
        ChatRoom::Advertising => PublicRoom::Advertising,
        ChatRoom::AdvertisingRookgaard => PublicRoom::AdvertisingRookgaard,
        ChatRoom::Tutor => PublicRoom::Tutor,
        ChatRoom::Gamemaster => PublicRoom::Gamemaster,
        ChatRoom::GuildLeaders => PublicRoom::GuildLeaders,
    }
}

impl PublicRoomState {
    pub fn matches(&self, admitted: &AdmittedSession) -> bool {
        self.admitted.as_ref().is_some_and(|current| {
            current.game_session_id == admitted.game_session_id
                && current.world_id == admitted.world_id
                && current.channel_id == admitted.channel_id
                && current.runtime_actor == admitted.runtime_actor
                && current.item_fence == admitted.item_fence
                && current.continuity.connection_generation
                    == admitted.continuity.connection_generation
                && self.selected
                    == admitted
                        .continuity
                        .selected_capabilities
                        .contains(CAPABILITY_CHAT_PUBLIC_CHANNELS_V1)
        })
    }

    pub fn can_join(&self, room: ChatRoom) -> bool {
        if room.requires_public_channels() && !self.selected {
            return false;
        }
        match self.facts {
            Some(facts) => facts.can_join(room_rule(room)),
            None => !self.known && !room.requires_public_channels(),
        }
    }
}

impl ChatRuntime {
    /// The existing private-channel list uses this view, including legacy negotiation.
    pub fn public_room_list(&self, session: GameSessionId) -> ChatRoomSet {
        let mut rooms = ChatRoomSet::default();
        if self.relay().is_none() {
            return rooms;
        }
        let Ok(sessions) = self.sessions.lock() else {
            return rooms;
        };
        let Some(entry) = sessions.get(&session) else {
            return rooms;
        };
        for room in ChatRoom::ALL {
            if entry.public_rooms.can_join(room) {
                rooms.insert(room);
            }
        }
        rooms
    }

    pub fn public_begin(&self, admitted: AdmittedSession) -> bool {
        let Ok(mut sessions) = self.sessions.lock() else {
            return false;
        };
        let Some(entry) = sessions.get_mut(&admitted.game_session_id) else {
            return false;
        };
        if entry.public_rooms.admitted.as_ref().is_some_and(|current| {
            current.continuity.connection_generation > admitted.continuity.connection_generation
                || (current.continuity.connection_generation
                    == admitted.continuity.connection_generation
                    && !entry.public_rooms.matches(&admitted))
        }) || admitted
            .item_fence
            .is_some_and(|fence| entry.character != Some(*fence.character_id.as_bytes()))
        {
            return false;
        }
        entry.public_rooms.admitted = Some(admitted);
        // oteryn-choice: capability 288 opts into Crystal's optional mount voices
        // (config.lua.dist:688-691). Bind it under the same connection-generation fence.
        entry.mount_sounds = admitted
            .continuity
            .selected_capabilities
            .contains(oteryn_protocol_oteryn::presentation::CAPABILITY_AMBIENT_SOUND_V1);
        entry.public_rooms.known = true;
        entry.public_rooms.selected = admitted
            .continuity
            .selected_capabilities
            .contains(CAPABILITY_CHAT_PUBLIC_CHANNELS_V1);
        entry.public_rooms.facts = None;
        // A replacement snapshot drops queued chat, including arrivals between chat_open
        // and this bound admission. Old-capability room lines cannot reach its new peer.
        entry.egress.clear();
        true
    }

    pub fn public_update(
        &self,
        admitted: &AdmittedSession,
        facts: Option<PublicChatFacts>,
    ) -> bool {
        let Ok(mut sessions) = self.sessions.lock() else {
            return false;
        };
        let Some(entry) = sessions.get_mut(&admitted.game_session_id) else {
            return false;
        };
        if !entry.public_rooms.matches(admitted) {
            return false;
        }
        entry.public_rooms.facts = facts;
        for room in ChatRoom::ALL {
            if !entry.public_rooms.can_join(room) {
                entry.rooms.remove(room);
            }
        }
        true
    }

    pub fn public_set_room(
        &self,
        admitted: &AdmittedSession,
        room: ChatRoom,
        open: bool,
    ) -> Option<ChatIntentResult> {
        if open && self.relay().is_none() {
            return Some(result(ChatDisposition::ChatUnavailable));
        }
        let mut sessions = self.sessions.lock().ok()?;
        let entry = sessions.get_mut(&admitted.game_session_id)?;
        if !entry.public_rooms.matches(admitted) {
            return None;
        }
        if open && !entry.public_rooms.can_join(room) {
            return Some(result(ChatDisposition::NotAllowed));
        }
        if open {
            entry.rooms.insert(room);
        } else {
            entry.rooms.remove(room);
        }
        Some(result(ChatDisposition::Ok))
    }

    pub fn public_show_rooms(&self, admitted: &AdmittedSession) -> ChatRoomSet {
        let Ok(mut sessions) = self.sessions.lock() else {
            return ChatRoomSet::default();
        };
        let Some(entry) = sessions.get_mut(&admitted.game_session_id) else {
            return ChatRoomSet::default();
        };
        if !entry.public_rooms.matches(admitted) {
            return ChatRoomSet::default();
        }
        entry.rooms_shown = entry.rooms;
        entry.rooms
    }

    /// The ordinary room-set delta is bound just like queued room lines.
    pub fn take_public_rooms_change(&self, admitted: &AdmittedSession) -> Option<ChatRoomSet> {
        let mut sessions = self.sessions.lock().ok()?;
        let entry = sessions.get_mut(&admitted.game_session_id)?;
        if !entry.public_rooms.matches(admitted) || entry.rooms == entry.rooms_shown {
            return None;
        }
        entry.rooms_shown = entry.rooms;
        Some(entry.rooms)
    }

    /// The existing drain calls this for public room candidates. A stale connection never
    /// consumes the replacement connection's queue, nor receives its newly negotiated rooms.
    pub fn accept_public_room_line(
        &self,
        admitted: &AdmittedSession,
        candidate: &ChatLine,
    ) -> Option<ChatLine> {
        let ChatLine::Room { room, .. } = candidate else {
            return None;
        };
        let mut sessions = self.sessions.lock().ok()?;
        let entry = sessions.get_mut(&admitted.game_session_id)?;
        if !entry.public_rooms.matches(admitted) || entry.egress.peek() != Some(candidate) {
            return None;
        }
        if entry.public_rooms.can_join(*room) && entry.rooms.contains(*room) {
            entry.egress.next_for_write()
        } else {
            entry.egress.next_for_write();
            entry.egress.delivered();
            None
        }
    }

    pub fn public_name(&self, admitted: &AdmittedSession) -> Option<CharacterName> {
        let sessions = self.sessions.lock().ok()?;
        let entry = sessions.get(&admitted.game_session_id)?;
        if !entry.public_rooms.matches(admitted) {
            return None;
        }
        CharacterName::parse(&entry.name).ok()
    }

    pub fn public_mute_wait(
        &self,
        admitted: &AdmittedSession,
        now: SemanticTimeMicros,
    ) -> Option<u32> {
        let sessions = self.sessions.lock().ok()?;
        let entry = sessions.get(&admitted.game_session_id)?;
        if !entry.public_rooms.matches(admitted) {
            return None;
        }
        entry.limiter.mute_wait_seconds(now)
    }

    pub fn public_send_gate(
        &self,
        admitted: &AdmittedSession,
        room: ChatRoom,
        now: SemanticTimeMicros,
    ) -> Option<ChatIntentResult> {
        if !self.relay_ready() {
            return Some(result(ChatDisposition::ChatUnavailable));
        }
        let Ok(mut sessions) = self.sessions.lock() else {
            return Some(result(ChatDisposition::ChatUnavailable));
        };
        let Some(entry) = sessions.get_mut(&admitted.game_session_id) else {
            return Some(result(ChatDisposition::ChatUnavailable));
        };
        if !entry.public_rooms.matches(admitted) {
            return Some(result(ChatDisposition::Rejected));
        }
        if !entry.rooms.contains(room) {
            return Some(result(ChatDisposition::RoomNotOpen));
        }
        // Global spam mute precedes the room-specific cooldown, as it does for mainland
        // Advertising in the shared limiter. This branch cannot consume a bucket line.
        if entry.limiter.is_muted(now) {
            return entry.limiter.pre_gate_relay(false, now).err().map(refusal);
        }
        let gm = entry
            .public_rooms
            .facts
            .is_some_and(|f| f.role.group_id >= 4);
        if !gm
            && room == ChatRoom::AdvertisingRookgaard
            && let Some(until) = entry
                .public_rooms
                .rook_ready_at
                .filter(|until| *until > now)
        {
            return Some(ChatIntentResult {
                disposition: ChatDisposition::Exhausted,
                wait_seconds: u32::try_from((until.get() - now.get()).div_ceil(1_000_000))
                    .unwrap_or(120),
            });
        }
        entry
            .limiter
            .pre_gate_relay(!gm && room == ChatRoom::Advertising, now)
            .err()
            .map(refusal)
    }

    pub fn public_claim_interval(
        &self,
        admitted: &AdmittedSession,
        room: ChatRoom,
        now: SemanticTimeMicros,
    ) -> Option<ChatIntentResult> {
        let Ok(mut sessions) = self.sessions.lock() else {
            return Some(result(ChatDisposition::ChatUnavailable));
        };
        let Some(entry) = sessions.get_mut(&admitted.game_session_id) else {
            return Some(result(ChatDisposition::ChatUnavailable));
        };
        if !entry.public_rooms.matches(admitted) {
            return Some(result(ChatDisposition::Rejected));
        }
        if entry
            .public_rooms
            .facts
            .is_some_and(|f| f.role.group_id >= 4)
        {
            return None;
        }
        if room == ChatRoom::Advertising {
            return entry.limiter.claim_advertising(now).err().map(refusal);
        }
        if room == ChatRoom::AdvertisingRookgaard {
            if let Some(until) = entry
                .public_rooms
                .rook_ready_at
                .filter(|until| *until > now)
            {
                return Some(ChatIntentResult {
                    disposition: ChatDisposition::Exhausted,
                    wait_seconds: u32::try_from((until.get() - now.get()).div_ceil(1_000_000))
                        .unwrap_or(120),
                });
            }
            // Crystal advertising-rook.lua:9, independent of mainland channel 5.
            entry.public_rooms.rook_ready_at = Some(SemanticTimeMicros::from_micros(
                now.get().saturating_add(120_000_000),
            ));
        }
        None
    }
}
