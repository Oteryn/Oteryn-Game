//! GUILD-WAR-1 bounded declaration and invitation lifecycle wire contract.
use crate::charm_wire::{
    CyclopediaWireError, WireResult, push_message_field, push_varint_field, read_bytes,
    read_varint, set_once,
};
pub const CAPABILITY_GUILD_WAR_V1: u32 = 103;
pub const CAPABILITY_GUILD_WAR_ESCROW_V1: u32 = 723;
pub const COMMAND_TYPE_GUILD_WAR_INTENT: u32 = 119;
pub const COMMAND_TYPE_GUILD_WAR_LIST: u32 = 6470;
pub const MAX_GUILD_WAR_REQUEST_BYTES: usize = 64;
pub const MAX_GUILD_WAR_STAKE: u32 = 2_000_000_000;
pub const MAX_GUILD_WAR_LIST_ENTRIES: usize = 50;
pub const MAX_GUILD_WAR_NAME_BYTES: usize = 64;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GuildWarIntent {
    /// Declare with zero stake. The server still reserves the war fee.
    Declare {
        opponent: [u8; 16],
        frag_limit: u16,
        duration_days: u16,
    },
    /// Each side reserves the same amount of gold from its Guild bank.
    DeclareStaked {
        opponent: [u8; 16],
        frag_limit: u16,
        duration_days: u16,
        stake_gold: u32,
    },
    /// Reserve the opposing Guild’s share and put the war in force.
    Accept { war: [u8; 16] },
    /// The opposing leader may refuse an unaccepted declaration.
    Refuse { war: [u8; 16] },
    /// The declaring leader may withdraw before the war qualifies to start.
    Cancel { war: [u8; 16] },
}
impl GuildWarIntent {
    #[must_use]
    pub const fn requires_escrow(self) -> bool {
        !matches!(self, Self::Declare { .. } | Self::Accept { .. })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GuildWarResult {
    pub code: u8,
    pub war: [u8; 16],
    /// Current declaring and opposing Guild frag totals, when supplied by the server.
    pub score: Option<[u16; 2]>,
    /// Current terminal reason (frag limit, duration, refusal, or cancellation), if ended.
    pub outcome: Option<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GuildWarGuildEntry {
    pub guild: [u8; 16],
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GuildWarEntry {
    pub war: [u8; 16],
    pub opponent: [u8; 16],
    pub opponent_name: String,
    pub state: u8,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GuildWarList {
    pub guilds: Vec<GuildWarGuildEntry>,
    pub wars: Vec<GuildWarEntry>,
}

fn uuid(bytes: &[u8]) -> WireResult<[u8; 16]> {
    let value: [u8; 16] = bytes
        .try_into()
        .map_err(|_| CyclopediaWireError::Malformed)?;
    if value[6] >> 4 != 7 || value[8] & 0xc0 != 0x80 {
        return Err(CyclopediaWireError::Malformed);
    }
    Ok(value)
}
pub fn encode_guild_war_intent(value: &GuildWarIntent) -> WireResult<Vec<u8>> {
    let mut out = Vec::new();
    match value {
        GuildWarIntent::Declare {
            opponent,
            frag_limit,
            duration_days,
        }
        | GuildWarIntent::DeclareStaked {
            opponent,
            frag_limit,
            duration_days,
            ..
        } => {
            uuid(opponent)?;
            push_varint_field(&mut out, 1, 1);
            push_message_field(&mut out, 2, opponent);
            push_varint_field(&mut out, 3, u64::from(*frag_limit));
            push_varint_field(&mut out, 4, u64::from(*duration_days));
            if let GuildWarIntent::DeclareStaked { stake_gold, .. } = value {
                if !(1..=MAX_GUILD_WAR_STAKE).contains(stake_gold) {
                    return Err(CyclopediaWireError::Malformed);
                }
                push_varint_field(&mut out, 5, u64::from(*stake_gold));
            }
        }
        GuildWarIntent::Accept { war }
        | GuildWarIntent::Refuse { war }
        | GuildWarIntent::Cancel { war } => {
            uuid(war)?;
            let kind = match value {
                GuildWarIntent::Accept { .. } => 2,
                GuildWarIntent::Refuse { .. } => 3,
                GuildWarIntent::Cancel { .. } => 4,
                _ => return Err(CyclopediaWireError::Malformed),
            };
            push_varint_field(&mut out, 1, kind);
            push_message_field(&mut out, 2, war);
        }
    }
    Ok(out)
}
pub fn decode_guild_war_intent(bytes: &[u8]) -> WireResult<GuildWarIntent> {
    if bytes.len() > MAX_GUILD_WAR_REQUEST_BYTES {
        return Err(CyclopediaWireError::LimitExceeded);
    }
    let (mut c, mut kind, mut id, mut frags, mut days, mut stake) =
        (0, None, None, None, None, None);
    while c < bytes.len() {
        match read_varint(bytes, &mut c)? {
            8 => set_once(&mut kind, read_varint(bytes, &mut c)?)?,
            18 => set_once(&mut id, uuid(read_bytes(bytes, &mut c)?)?)?,
            24 => set_once(
                &mut frags,
                u16::try_from(read_varint(bytes, &mut c)?)
                    .map_err(|_| CyclopediaWireError::Malformed)?,
            )?,
            32 => set_once(
                &mut days,
                u16::try_from(read_varint(bytes, &mut c)?)
                    .map_err(|_| CyclopediaWireError::Malformed)?,
            )?,
            40 => set_once(
                &mut stake,
                u32::try_from(read_varint(bytes, &mut c)?)
                    .map_err(|_| CyclopediaWireError::Malformed)?,
            )?,
            _ => return Err(CyclopediaWireError::Malformed),
        }
    }
    match (kind, id, frags, days, stake) {
        (Some(1), Some(opponent), Some(frag_limit), Some(duration_days), None) => {
            Ok(GuildWarIntent::Declare {
                opponent,
                frag_limit,
                duration_days,
            })
        }
        (
            Some(1),
            Some(opponent),
            Some(frag_limit),
            Some(duration_days),
            Some(stake_gold @ 1..=MAX_GUILD_WAR_STAKE),
        ) => Ok(GuildWarIntent::DeclareStaked {
            opponent,
            frag_limit,
            duration_days,
            stake_gold,
        }),
        (Some(2), Some(war), None, None, None) => Ok(GuildWarIntent::Accept { war }),
        (Some(3), Some(war), None, None, None) => Ok(GuildWarIntent::Refuse { war }),
        (Some(4), Some(war), None, None, None) => Ok(GuildWarIntent::Cancel { war }),
        _ => Err(CyclopediaWireError::Malformed),
    }
}
pub fn encode_guild_war_result(value: &GuildWarResult) -> WireResult<Vec<u8>> {
    uuid(&value.war)?;
    let mut out = Vec::new();
    push_varint_field(&mut out, 1, u64::from(value.code));
    push_message_field(&mut out, 2, &value.war);
    if let Some([declaring, opposing]) = value.score {
        push_varint_field(&mut out, 3, u64::from(declaring));
        push_varint_field(&mut out, 4, u64::from(opposing));
    }
    if let Some(outcome) = value.outcome {
        push_varint_field(&mut out, 5, u64::from(outcome));
    }
    Ok(out)
}
pub fn decode_guild_war_result(bytes: &[u8]) -> WireResult<GuildWarResult> {
    let (mut c, mut code, mut war, mut declaring, mut opposing, mut outcome) =
        (0, None, None, None, None, None);
    while c < bytes.len() {
        match read_varint(bytes, &mut c)? {
            8 => set_once(
                &mut code,
                u8::try_from(read_varint(bytes, &mut c)?)
                    .map_err(|_| CyclopediaWireError::Malformed)?,
            )?,
            18 => set_once(&mut war, uuid(read_bytes(bytes, &mut c)?)?)?,
            24 => set_once(
                &mut declaring,
                u16::try_from(read_varint(bytes, &mut c)?)
                    .map_err(|_| CyclopediaWireError::Malformed)?,
            )?,
            32 => set_once(
                &mut opposing,
                u16::try_from(read_varint(bytes, &mut c)?)
                    .map_err(|_| CyclopediaWireError::Malformed)?,
            )?,
            40 => set_once(
                &mut outcome,
                u8::try_from(read_varint(bytes, &mut c)?)
                    .map_err(|_| CyclopediaWireError::Malformed)?,
            )?,
            _ => return Err(CyclopediaWireError::Malformed),
        }
    }
    let score = match (declaring, opposing) {
        (Some(declaring), Some(opposing)) => Some([declaring, opposing]),
        (None, None) => None,
        _ => return Err(CyclopediaWireError::Malformed),
    };
    Ok(GuildWarResult {
        code: code.ok_or(CyclopediaWireError::Malformed)?,
        war: war.ok_or(CyclopediaWireError::Malformed)?,
        score,
        outcome,
    })
}

pub fn encode_guild_war_list(value: &GuildWarList) -> WireResult<Vec<u8>> {
    if value.guilds.len() > MAX_GUILD_WAR_LIST_ENTRIES
        || value.wars.len() > MAX_GUILD_WAR_LIST_ENTRIES
    {
        return Err(CyclopediaWireError::Malformed);
    }
    let mut out = Vec::new();
    for entry in &value.guilds {
        uuid(&entry.guild)?;
        if entry.name.is_empty() || entry.name.len() > MAX_GUILD_WAR_NAME_BYTES {
            return Err(CyclopediaWireError::Malformed);
        }
        let mut message = Vec::new();
        push_message_field(&mut message, 1, &entry.guild);
        push_message_field(&mut message, 2, entry.name.as_bytes());
        push_message_field(&mut out, 1, &message);
    }
    for entry in &value.wars {
        uuid(&entry.war)?;
        uuid(&entry.opponent)?;
        if entry.opponent_name.is_empty() || entry.opponent_name.len() > MAX_GUILD_WAR_NAME_BYTES {
            return Err(CyclopediaWireError::Malformed);
        }
        let mut message = Vec::new();
        push_message_field(&mut message, 1, &entry.war);
        push_message_field(&mut message, 2, &entry.opponent);
        push_message_field(&mut message, 3, entry.opponent_name.as_bytes());
        push_varint_field(&mut message, 4, u64::from(entry.state));
        push_message_field(&mut out, 2, &message);
    }
    Ok(out)
}

fn string(bytes: &[u8]) -> WireResult<String> {
    if bytes.is_empty() || bytes.len() > MAX_GUILD_WAR_NAME_BYTES {
        return Err(CyclopediaWireError::Malformed);
    }
    String::from_utf8(bytes.to_vec()).map_err(|_| CyclopediaWireError::Malformed)
}

pub fn decode_guild_war_list(bytes: &[u8]) -> WireResult<GuildWarList> {
    let (mut cursor, mut guilds, mut wars) = (0, Vec::new(), Vec::new());
    while cursor < bytes.len() {
        match read_varint(bytes, &mut cursor)? {
            10 if guilds.len() < MAX_GUILD_WAR_LIST_ENTRIES => {
                let message = read_bytes(bytes, &mut cursor)?;
                let (mut c, mut guild, mut name) = (0, None, None);
                while c < message.len() {
                    match read_varint(message, &mut c)? {
                        10 => set_once(&mut guild, uuid(read_bytes(message, &mut c)?)?)?,
                        18 => set_once(&mut name, string(read_bytes(message, &mut c)?)?)?,
                        _ => return Err(CyclopediaWireError::Malformed),
                    }
                }
                guilds.push(GuildWarGuildEntry {
                    guild: guild.ok_or(CyclopediaWireError::Malformed)?,
                    name: name.ok_or(CyclopediaWireError::Malformed)?,
                });
            }
            18 if wars.len() < MAX_GUILD_WAR_LIST_ENTRIES => {
                let message = read_bytes(bytes, &mut cursor)?;
                let (mut c, mut war, mut opponent, mut name, mut state) =
                    (0, None, None, None, None);
                while c < message.len() {
                    match read_varint(message, &mut c)? {
                        10 => set_once(&mut war, uuid(read_bytes(message, &mut c)?)?)?,
                        18 => set_once(&mut opponent, uuid(read_bytes(message, &mut c)?)?)?,
                        26 => set_once(&mut name, string(read_bytes(message, &mut c)?)?)?,
                        32 => set_once(
                            &mut state,
                            u8::try_from(read_varint(message, &mut c)?)
                                .map_err(|_| CyclopediaWireError::Malformed)?,
                        )?,
                        _ => return Err(CyclopediaWireError::Malformed),
                    }
                }
                wars.push(GuildWarEntry {
                    war: war.ok_or(CyclopediaWireError::Malformed)?,
                    opponent: opponent.ok_or(CyclopediaWireError::Malformed)?,
                    opponent_name: name.ok_or(CyclopediaWireError::Malformed)?,
                    state: state.ok_or(CyclopediaWireError::Malformed)?,
                });
            }
            _ => return Err(CyclopediaWireError::Malformed),
        }
    }
    Ok(GuildWarList { guilds, wars })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn round_trip() -> WireResult<()> {
        let mut id = [1; 16];
        id[6] = 0x71;
        id[8] = 0x81;
        for value in [
            GuildWarIntent::Declare {
                opponent: id,
                frag_limit: 100,
                duration_days: 14,
            },
            GuildWarIntent::DeclareStaked {
                opponent: id,
                frag_limit: 100,
                duration_days: 14,
                stake_gold: MAX_GUILD_WAR_STAKE,
            },
            GuildWarIntent::Accept { war: id },
            GuildWarIntent::Refuse { war: id },
            GuildWarIntent::Cancel { war: id },
        ] {
            assert_eq!(
                decode_guild_war_intent(&encode_guild_war_intent(&value)?),
                Ok(value)
            );
        }
        let mut accept = encode_guild_war_intent(&GuildWarIntent::Accept { war: id })?;
        push_varint_field(&mut accept, 5, 1);
        assert!(decode_guild_war_intent(&accept).is_err());
        for stake_gold in [0, MAX_GUILD_WAR_STAKE + 1] {
            assert!(
                encode_guild_war_intent(&GuildWarIntent::DeclareStaked {
                    opponent: id,
                    frag_limit: 100,
                    duration_days: 14,
                    stake_gold
                })
                .is_err()
            );
        }
        assert!(decode_guild_war_intent(&[0; 65]).is_err());
        let list = GuildWarList {
            guilds: vec![GuildWarGuildEntry {
                guild: id,
                name: "Opponent Guild".into(),
            }],
            wars: vec![GuildWarEntry {
                war: id,
                opponent: id,
                opponent_name: "Opponent Guild".into(),
                state: 1,
            }],
        };
        assert_eq!(
            decode_guild_war_list(&encode_guild_war_list(&list)?),
            Ok(list)
        );
        let result = GuildWarResult {
            code: 1,
            war: id,
            score: Some([17, 9]),
            outcome: Some(1),
        };
        assert_eq!(
            decode_guild_war_result(&encode_guild_war_result(&result)?),
            Ok(result)
        );
        let legacy = GuildWarResult {
            code: 1,
            war: id,
            score: None,
            outcome: None,
        };
        assert_eq!(
            decode_guild_war_result(&encode_guild_war_result(&legacy)?),
            Ok(legacy)
        );
        Ok(())
    }
}
