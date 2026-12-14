//! ZONES-NOLOGOUT-1 and RAIDS-GLOBAL: the existing server-message domain.
//! Legacy status-text bytes are unchanged; raid warnings and advances retain
//! their source kind without changing the separate tutorial notice codec.
pub use crate::charm_wire::CyclopediaWireError as ServerMessageError;
use crate::charm_wire::{
    WireResult, push_message_field, push_nonzero_varint_field, push_varint_field, read_bytes,
    read_uint32, read_varint, set_once,
};

pub const CAPABILITY_ZONES_NOLOGOUT_V1: u32 = 92;
pub const CAPABILITY_SERVER_MESSAGE_CATEGORY_V1: u32 = 575;
pub const CAPABILITY_BOSS_DEFEATED_V1: u32 = 615;
pub const CAPABILITY_LEADER_MONSTER_KILLED_V1: u32 = 748;
pub const STATE_DOMAIN_SERVER_MESSAGES: u32 = 57;
pub const MAX_SERVER_MOTD_BYTES: usize = 255;
pub const SERVER_MESSAGES_EMPTY_SNAPSHOT: &[u8] = &[8, 1];
pub const NO_LOGOUT_MESSAGE: &str = "You can not logout here.";
pub const IN_FIGHT_MESSAGE: &str = "You may not logout during or immediately after a fight!";
const MAX_LEADER_CREATURE_KEY_BYTES: usize = 128;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ServerMessage {
    StatusText(String),
    Warning(String),
    Advance(String),
    BossDefeated(String),
    LeaderMonsterKilled { creature: String, charm_points: u32 },
}

impl ServerMessage {
    #[must_use]
    pub fn required_capability(&self) -> Option<u32> {
        match self {
            Self::BossDefeated(_) => Some(CAPABILITY_BOSS_DEFEATED_V1),
            Self::LeaderMonsterKilled { .. } => Some(CAPABILITY_LEADER_MONSTER_KILLED_V1),
            Self::StatusText(_) | Self::Warning(_) | Self::Advance(_) => None,
        }
    }
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum ServerMessageCategory {
    #[default]
    Default = 0,
    Global = 1,
    Raid = 2,
    System = 3,
    TeamFinder = 4,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerNotification {
    pub message: ServerMessage,
    pub category: ServerMessageCategory,
}

impl From<ServerMessage> for ServerNotification {
    fn from(message: ServerMessage) -> Self {
        Self {
            message,
            category: ServerMessageCategory::Default,
        }
    }
}

pub fn encode_server_notification(notice: &ServerNotification) -> WireResult<Vec<u8>> {
    let mut payload = encode_server_message(&notice.message)?;
    if notice.category != ServerMessageCategory::Default {
        push_varint_field(&mut payload, 6, notice.category as u64);
    }
    Ok(payload)
}

pub fn encode_server_message(message: &ServerMessage) -> WireResult<Vec<u8>> {
    let (field, text) = match message {
        ServerMessage::StatusText(text) => (2, text),
        ServerMessage::Warning(text) => (3, text),
        ServerMessage::Advance(text) => (4, text),
        ServerMessage::BossDefeated(key) => (5, key),
        ServerMessage::LeaderMonsterKilled {
            creature,
            charm_points,
        } => {
            validate_leader_creature_key(creature)?;
            let mut notice = Vec::new();
            push_message_field(&mut notice, 1, creature.as_bytes());
            push_nonzero_varint_field(&mut notice, 2, u64::from(*charm_points));
            let mut bytes = Vec::new();
            push_message_field(&mut bytes, 7, &notice);
            return Ok(bytes);
        }
    };
    if text.is_empty() || text.len() > MAX_SERVER_MOTD_BYTES {
        return Err(ServerMessageError::Malformed);
    }
    let mut bytes = Vec::new();
    push_message_field(&mut bytes, field, text.as_bytes());
    Ok(bytes)
}

pub fn decode_server_message(bytes: &[u8]) -> WireResult<ServerMessage> {
    Ok(decode_server_notification(bytes)?.message)
}

pub fn decode_server_notification(bytes: &[u8]) -> WireResult<ServerNotification> {
    if bytes.len() > 260 {
        return Err(ServerMessageError::LimitExceeded);
    }
    let mut cursor = 0;
    let tag = read_varint(bytes, &mut cursor)?;
    if !matches!(tag, 0x12 | 0x1a | 0x22 | 0x2a | 0x3a) {
        return Err(ServerMessageError::Malformed);
    }
    let body = read_bytes(bytes, &mut cursor)?;
    let message = if tag == 0x3a {
        decode_leader_monster_killed(body)?
    } else {
        if body.is_empty() || body.len() > MAX_SERVER_MOTD_BYTES {
            return Err(ServerMessageError::Malformed);
        }
        let text = std::str::from_utf8(body)
            .map_err(|_| ServerMessageError::Malformed)?
            .to_owned();
        match tag {
            0x12 => ServerMessage::StatusText(text),
            0x1a => ServerMessage::Warning(text),
            0x22 => ServerMessage::Advance(text),
            0x2a => ServerMessage::BossDefeated(text),
            _ => return Err(ServerMessageError::Malformed),
        }
    };
    let category = if cursor == bytes.len() {
        ServerMessageCategory::Default
    } else {
        // Field 5 varint was emitted by the staging version of capability 575.
        if !matches!(read_varint(bytes, &mut cursor)?, 0x30 | 0x28) {
            return Err(ServerMessageError::Malformed);
        }
        match read_varint(bytes, &mut cursor)? {
            1 => ServerMessageCategory::Global,
            2 => ServerMessageCategory::Raid,
            3 => ServerMessageCategory::System,
            4 => ServerMessageCategory::TeamFinder,
            _ => return Err(ServerMessageError::Malformed),
        }
    };
    if cursor != bytes.len() {
        return Err(ServerMessageError::Malformed);
    }
    Ok(ServerNotification { message, category })
}

fn validate_leader_creature_key(creature: &str) -> WireResult<()> {
    if creature.len() <= MAX_LEADER_CREATURE_KEY_BYTES
        && creature
            .strip_prefix("oteryn:creature.")
            .is_some_and(|name| {
                !name.is_empty()
                    && name.bytes().all(|byte| {
                        byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_'
                    })
            })
    {
        Ok(())
    } else {
        Err(ServerMessageError::Malformed)
    }
}

fn decode_leader_monster_killed(bytes: &[u8]) -> WireResult<ServerMessage> {
    let mut cursor = 0;
    let mut creature = None;
    let mut charm_points = None;
    while cursor < bytes.len() {
        match read_varint(bytes, &mut cursor)? {
            0x0a => {
                let key = std::str::from_utf8(read_bytes(bytes, &mut cursor)?)
                    .map_err(|_| ServerMessageError::Malformed)?;
                validate_leader_creature_key(key)?;
                set_once(&mut creature, key)?;
            }
            0x10 => set_once(&mut charm_points, read_uint32(bytes, &mut cursor)?)?,
            _ => return Err(ServerMessageError::Malformed),
        }
    }
    Ok(ServerMessage::LeaderMonsterKilled {
        creature: creature.ok_or(ServerMessageError::Malformed)?.to_owned(),
        charm_points: charm_points.unwrap_or_default(),
    })
}

#[cfg(test)]
#[path = "zones_nologout_tests.rs"]
mod tests;

pub const CAPABILITY_PLAYER_STATUS_V1: u32 = 600;
pub const COMMAND_TYPE_PLAYER_STATUS_QUERY: u32 = 6363;

pub fn encode_player_status_query(
    target: crate::world_spatial_entities::EntityRef,
) -> Option<[u8; 24]> {
    if target.identity == [0; 16] || target.generation == 0 {
        return None;
    }
    let mut bytes = [0; 24];
    bytes[..16].copy_from_slice(&target.identity);
    bytes[16..].copy_from_slice(&target.generation.to_be_bytes());
    Some(bytes)
}

pub fn decode_player_status_query(
    bytes: &[u8],
) -> Option<crate::world_spatial_entities::EntityRef> {
    let (&identity, generation) = bytes.split_first_chunk::<16>()?;
    let generation = u64::from_be_bytes(generation.try_into().ok()?);
    (identity != [0; 16] && generation != 0).then_some(crate::world_spatial_entities::EntityRef {
        identity,
        generation,
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum PlayerPresence {
    Online = 1,
    Away = 2,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlayerStatus {
    pub presence: PlayerPresence,
    pub no_logout: bool,
}

impl PlayerStatus {
    pub fn encode(self) -> [u8; 2] {
        [self.presence as u8, u8::from(self.no_logout)]
    }

    pub fn decode(bytes: &[u8]) -> Option<Self> {
        let [presence, no_logout @ 0..=1] = *bytes else {
            return None;
        };
        Some(Self {
            presence: match presence {
                1 => PlayerPresence::Online,
                2 => PlayerPresence::Away,
                _ => return None,
            },
            no_logout: no_logout == 1,
        })
    }
}
