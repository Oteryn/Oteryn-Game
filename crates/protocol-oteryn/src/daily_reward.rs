//! DAILY30B one-click daily rewards; the v1 allocation remains registered history.
//!
//! Offered by the composed server only with admitted reward content. Epoch,
//! vocation and Premium authority never come from the client.
//! Payload schemas: `docs/contracts/protocol-oteryn/v1/daily-reward-v2.md`.

pub const CAPABILITY_DAILY_REWARD_V1: u32 = 32;
pub const CAPABILITY_DAILY_REWARD_V2: u32 = 182;
pub const CAPABILITY_DAILY_REWARD_ACCESS_V1: u32 = 580;
pub const COMMAND_TYPE_DAILY_REWARD_CLAIM: u32 = 354;
pub const COMMAND_TYPE_DAILY_REWARD_QUERY: u32 = 355;
pub const COMMAND_TYPE_DAILY_REWARD_REMOTE_CLAIM: u32 = 6321;
pub const COMMAND_TYPE_DAILY_REWARD_REMOTE_QUERY: u32 = 6322;
pub const STATE_DOMAIN_DAILY_REWARD: u32 = 24;
pub const MAX_DAILY_REWARD_CLAIM_BYTES: usize = 0;
pub const MAX_DAILY_REWARD_VIEW_BYTES: usize = 128;
pub const MAX_DAILY_REWARD_RESULT_BYTES: usize = 20;

use crate::charm_wire::{
    CyclopediaWireError, WireResult, push_message_field, push_varint_field, read_uint32,
    read_uint32_fields, read_varint, set_once,
};

/// One click; the server resolves day, tier and every reward amount.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DailyRewardClaim;

impl DailyRewardClaim {
    pub fn decode(bytes: &[u8]) -> WireResult<Self> {
        decode_daily_reward_query(bytes)?;
        Ok(Self)
    }
}

/// Decodes the extension to a local or remote claim's refused disposition.
pub fn decode_claim_refusal(payload: &[u8]) -> WireResult<crate::refusal_detail::RefusalDetail> {
    use crate::refusal_detail::{RefusalDetail, split_command_refusal_detail};
    match split_command_refusal_detail(payload)? {
        (
            [8, 7],
            Some(
                detail @ (RefusalDetail::PendingAction
                | RefusalDetail::NoPlayerControl
                | RefusalDetail::ContentUnavailable
                | RefusalDetail::AuthorityChanged),
            ),
        ) => Ok(detail),
        _ => Err(CyclopediaWireError::Malformed),
    }
}

/// Exactly the seven registered result codes. Only CLAIMED carries a UUIDv7.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DailyRewardResult {
    pub disposition: u8,
    pub transaction_id: Option<[u8; 16]>,
}

impl DailyRewardResult {
    pub fn encode(self) -> WireResult<Vec<u8>> {
        if !(1..=7).contains(&self.disposition)
            || (self.disposition == 1) != self.transaction_id.is_some()
            || self
                .transaction_id
                .is_some_and(|id| id[6] >> 4 != 7 || id[8] >> 6 != 2)
        {
            return Err(CyclopediaWireError::Malformed);
        }
        let mut bytes = Vec::new();
        push_varint_field(&mut bytes, 1, u64::from(self.disposition));
        if let Some(id) = self.transaction_id {
            push_message_field(&mut bytes, 2, &id);
        }
        Ok(bytes)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DailyRewardWall {
    pub lane_day: u8,
    pub streak: u32,
    pub jokers: u8,
    pub claimed: bool,
    pub claim_enabled: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DailyRewardAccess {
    pub remote_eligible: bool,
    pub instant_access_tokens: u32,
}

impl DailyRewardWall {
    pub fn decode(bytes: &[u8]) -> WireResult<Self> {
        Self::from_fields(wall_fields(bytes)?)
    }

    pub fn decode_remote(bytes: &[u8]) -> WireResult<(Self, DailyRewardAccess)> {
        let [
            day,
            streak,
            jokers,
            claimed,
            enabled,
            None,
            Some(eligible),
            Some(tokens),
        ] = wall_fields(bytes)?
        else {
            return Err(CyclopediaWireError::Malformed);
        };
        Ok((
            Self::from_fields([day, streak, jokers, claimed, enabled])?,
            DailyRewardAccess {
                remote_eligible: wall_bool(eligible)?,
                instant_access_tokens: tokens,
            },
        ))
    }

    fn from_fields(fields: [Option<u32>; 5]) -> WireResult<Self> {
        let [
            Some(lane_day),
            Some(streak),
            Some(jokers),
            Some(claimed),
            Some(claim_enabled),
        ] = fields
        else {
            return Err(CyclopediaWireError::Malformed);
        };
        let wall = Self {
            lane_day: u8::try_from(lane_day).map_err(|_| CyclopediaWireError::Malformed)?,
            streak,
            jokers: u8::try_from(jokers).map_err(|_| CyclopediaWireError::Malformed)?,
            claimed: wall_bool(claimed)?,
            claim_enabled: wall_bool(claim_enabled)?,
        };
        wall.validate()?;
        Ok(wall)
    }

    fn validate(self) -> WireResult<()> {
        if !(1..=30).contains(&self.lane_day) || self.streak > 100_000 || self.jokers > 3 {
            return Err(CyclopediaWireError::Malformed);
        }
        Ok(())
    }

    pub fn encode_remote(
        self,
        remote_eligible: bool,
        instant_access_tokens: u32,
    ) -> WireResult<Vec<u8>> {
        let mut bytes = self.encode()?;
        push_varint_field(&mut bytes, 7, u64::from(remote_eligible));
        push_varint_field(&mut bytes, 8, u64::from(instant_access_tokens));
        Ok(bytes)
    }

    /// V2 claim status; tier and reward amounts are resolved by the server.
    pub fn encode(self) -> WireResult<Vec<u8>> {
        self.validate()?;
        let mut bytes = Vec::new();
        for (field, value) in [
            u64::from(self.lane_day),
            u64::from(self.streak),
            u64::from(self.jokers),
            u64::from(self.claimed),
            u64::from(self.claim_enabled),
        ]
        .into_iter()
        .enumerate()
        {
            push_varint_field(&mut bytes, field as u64 + 1, value);
        }
        Ok(bytes)
    }
}

fn wall_fields<const N: usize>(bytes: &[u8]) -> WireResult<[Option<u32>; N]> {
    if bytes.len() > MAX_DAILY_REWARD_VIEW_BYTES {
        return Err(CyclopediaWireError::LimitExceeded);
    }
    let mut cursor = 0;
    let mut fields = [None; N];
    while cursor < bytes.len() {
        let key = read_varint(bytes, &mut cursor)?;
        let field = usize::try_from(key >> 3).map_err(|_| CyclopediaWireError::Malformed)?;
        if key & 7 != 0 || field == 0 {
            return Err(CyclopediaWireError::Malformed);
        }
        let slot = fields
            .get_mut(field - 1)
            .ok_or(CyclopediaWireError::Malformed)?;
        set_once(slot, read_uint32(bytes, &mut cursor)?)?;
    }
    Ok(fields)
}

fn wall_bool(value: u32) -> WireResult<bool> {
    match value {
        0 => Ok(false),
        1 => Ok(true),
        _ => Err(CyclopediaWireError::Malformed),
    }
}

/// An empty message is the only query. It never carries claim authority.
pub fn decode_daily_reward_query(bytes: &[u8]) -> WireResult<()> {
    let [] = read_uint32_fields::<0>(bytes)?;
    Ok(())
}

#[cfg(test)]
#[path = "daily_reward_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "daily_reward_codec_tests.rs"]
mod codec_tests;
#[path = "daily_reward_details.rs"]
pub mod details;

#[cfg(test)]
#[path = "daily_reward/picker_tests.rs"]
mod picker_tests;

#[path = "daily_reward/picker.rs"]
pub mod picker;

#[cfg(test)]
#[path = "daily_reward/returner_tests.rs"]
mod returner_tests;

#[path = "daily_reward/returner.rs"]
pub mod returner;
