//! GUILD-WAR-1 bounded declaration and invitation lifecycle wire contract.
use crate::charm_wire::{
    CyclopediaWireError, WireResult, push_message_field, push_varint_field, read_bytes,
    read_varint, set_once,
};
pub const CAPABILITY_GUILD_WAR_V1: u32 = 103;
pub const CAPABILITY_GUILD_WAR_ESCROW_V1: u32 = 723;
pub const CAPABILITY_GUILD_WAR_STAKES_V1: u32 = 750;
pub const COMMAND_TYPE_GUILD_WAR_INTENT: u32 = 119;
pub const MAX_GUILD_WAR_REQUEST_BYTES: usize = 64;
pub const MAX_GUILD_WAR_RESULT_BYTES: usize = 32;
pub const MAX_GUILD_WAR_STAKE: u32 = 2_000_000_000;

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
    DeclareWithStakes {
        opponent: [u8; 16],
        frag_limit: u16,
        duration_days: u16,
        stakes: GuildWarStakes,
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
pub struct GuildWarStakes {
    pub declaring: u32,
    pub opposing: u32,
}

impl GuildWarStakes {
    fn valid(self) -> bool {
        self.declaring <= MAX_GUILD_WAR_STAKE && self.opposing <= MAX_GUILD_WAR_STAKE
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GuildWarResult {
    pub code: u8,
    pub war: [u8; 16],
    pub stakes: Option<GuildWarStakes>,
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
        }
        | GuildWarIntent::DeclareWithStakes {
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
            if let GuildWarIntent::DeclareWithStakes { stakes, .. } = value {
                if !stakes.valid() {
                    return Err(CyclopediaWireError::Malformed);
                }
                push_varint_field(&mut out, 5, u64::from(stakes.declaring));
                push_varint_field(&mut out, 6, u64::from(stakes.opposing));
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
    let (mut c, mut kind, mut id, mut frags, mut days, mut stake, mut opposing) =
        (0, None, None, None, None, None, None);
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
            48 => set_once(&mut opposing, read_stake(bytes, &mut c)?)?,
            _ => return Err(CyclopediaWireError::Malformed),
        }
    }
    match (kind, id, frags, days, stake, opposing) {
        (Some(1), Some(opponent), Some(frag_limit), Some(duration_days), None, None) => {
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
            None,
        ) => Ok(GuildWarIntent::DeclareStaked {
            opponent,
            frag_limit,
            duration_days,
            stake_gold,
        }),
        (
            Some(1),
            Some(opponent),
            Some(frag_limit),
            Some(duration_days),
            Some(declaring @ 0..=MAX_GUILD_WAR_STAKE),
            Some(opposing),
        ) => Ok(GuildWarIntent::DeclareWithStakes {
            opponent,
            frag_limit,
            duration_days,
            stakes: GuildWarStakes {
                declaring,
                opposing,
            },
        }),
        (Some(2), Some(war), None, None, None, None) => Ok(GuildWarIntent::Accept { war }),
        (Some(3), Some(war), None, None, None, None) => Ok(GuildWarIntent::Refuse { war }),
        (Some(4), Some(war), None, None, None, None) => Ok(GuildWarIntent::Cancel { war }),
        _ => Err(CyclopediaWireError::Malformed),
    }
}
fn read_stake(bytes: &[u8], cursor: &mut usize) -> WireResult<u32> {
    let amount = read_varint(bytes, cursor)?;
    if amount > u64::from(MAX_GUILD_WAR_STAKE) {
        return Err(CyclopediaWireError::Malformed);
    }
    u32::try_from(amount).map_err(|_| CyclopediaWireError::Malformed)
}

pub fn encode_guild_war_result(value: &GuildWarResult) -> WireResult<Vec<u8>> {
    uuid(&value.war)?;
    let mut out = Vec::new();
    push_varint_field(&mut out, 1, u64::from(value.code));
    push_message_field(&mut out, 2, &value.war);
    if let Some(stakes) = value.stakes {
        if value.code != 1 || !stakes.valid() {
            return Err(CyclopediaWireError::Malformed);
        }
        push_varint_field(&mut out, 3, u64::from(stakes.declaring));
        push_varint_field(&mut out, 4, u64::from(stakes.opposing));
    }
    Ok(out)
}
pub fn decode_guild_war_result(bytes: &[u8]) -> WireResult<GuildWarResult> {
    if bytes.len() > MAX_GUILD_WAR_RESULT_BYTES {
        return Err(CyclopediaWireError::LimitExceeded);
    }
    let (mut c, mut code, mut war, mut declaring, mut opposing) = (0, None, None, None, None);
    while c < bytes.len() {
        match read_varint(bytes, &mut c)? {
            8 => set_once(
                &mut code,
                u8::try_from(read_varint(bytes, &mut c)?)
                    .map_err(|_| CyclopediaWireError::Malformed)?,
            )?,
            18 => set_once(&mut war, uuid(read_bytes(bytes, &mut c)?)?)?,
            24 => set_once(&mut declaring, read_stake(bytes, &mut c)?)?,
            32 => set_once(&mut opposing, read_stake(bytes, &mut c)?)?,
            _ => return Err(CyclopediaWireError::Malformed),
        }
    }
    Ok(GuildWarResult {
        code: code.ok_or(CyclopediaWireError::Malformed)?,
        war: war.ok_or(CyclopediaWireError::Malformed)?,
        stakes: match (declaring, opposing) {
            (None, None) => None,
            (Some(declaring), Some(opposing)) if code == Some(1) => Some(GuildWarStakes {
                declaring,
                opposing,
            }),
            _ => return Err(CyclopediaWireError::Malformed),
        },
    })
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
        Ok(())
    }
}
