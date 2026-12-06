//! Recover the original committed reply for a proficiency submission.
use crate::GameSessionId;
use crate::weapon_proficiency::{ModificationReply, SelectPerkReply};
use crate::weapon_proficiency_state::{MAX_REPLY_BYTES, State};
use std::num::NonZeroU64;

pub const CAPABILITY_WEAPON_PROFICIENCY_RECEIPT_V1: u32 = 736;
pub const COMMAND_TYPE_WEAPON_PROFICIENCY_RECEIPT: u32 = 6476;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Submission {
    Select = 1,
    Modify = 2,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Request {
    pub actor_placement: [u8; 16],
    pub original_session: GameSessionId,
    pub original_command_id: NonZeroU64,
    pub submission: Submission,
}

impl Request {
    pub fn encode(self) -> [u8; 41] {
        let mut bytes = [0; 41];
        bytes[..16].copy_from_slice(&self.actor_placement);
        bytes[16..32].copy_from_slice(self.original_session.as_bytes());
        bytes[32..40].copy_from_slice(&self.original_command_id.get().to_be_bytes());
        bytes[40] = self.submission as u8;
        bytes
    }

    pub fn decode(bytes: &[u8]) -> Option<Self> {
        let (&kind, placement) = bytes.split_last()?;
        let (actor_placement, rest) = placement.split_at_checked(16)?;
        let (session, id) = rest.split_at_checked(16)?;
        Some(Self {
            actor_placement: actor_placement.try_into().ok()?,
            original_session: GameSessionId::decode(session).ok()?,
            original_command_id: NonZeroU64::new(u64::from_be_bytes(id.try_into().ok()?))?,
            submission: match kind {
                1 => Submission::Select,
                2 => Submission::Modify,
                _ => return None,
            },
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reply {
    NotFound,
    Selected(SelectPerkReply),
    Modified(ModificationReply),
}

impl Reply {
    pub fn encode(&self) -> Option<Vec<u8>> {
        let mut bytes = Vec::new();
        match self {
            Self::NotFound => bytes.push(0),
            Self::Selected(reply) => {
                bytes.push(Submission::Select as u8);
                bytes.extend(reply.encode()?);
            }
            Self::Modified(reply) => {
                bytes.push(Submission::Modify as u8);
                bytes.extend(reply.encode());
            }
        }
        Some(bytes)
    }

    pub fn decode(bytes: &[u8]) -> Option<Self> {
        match bytes {
            [0] => Some(Self::NotFound),
            [1, reply @ ..] => SelectPerkReply::decode(reply).map(Self::Selected),
            [2, reply @ ..] => ModificationReply::decode(reply).map(Self::Modified),
            _ => None,
        }
    }
}

/// Decode command 732's reply when capability 736 was also selected.
pub fn decode_state_with_actor(bytes: &[u8]) -> Option<(State, [u8; 16])> {
    if bytes.len() > MAX_REPLY_BYTES {
        return None;
    }
    let (state, actor) = bytes.split_at_checked(bytes.len().checked_sub(16)?)?;
    Some((State::decode(state)?, actor.try_into().ok()?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn proficiency_receipt_requires_a_complete_canonical_key()
    -> Result<(), crate::FoundationProtocolError> {
        let mut session = [0; 16];
        session[6] = 0x70;
        session[8] = 0x80;
        let request = Request {
            actor_placement: [3; 16],
            original_session: GameSessionId::decode(&session)?,
            original_command_id: NonZeroU64::MAX,
            submission: Submission::Modify,
        };
        let encoded = request.encode();
        assert_eq!(Request::decode(&encoded), Some(request));
        for len in 0..encoded.len() {
            assert_eq!(Request::decode(&encoded[..len]), None);
        }
        let mut invalid = encoded;
        invalid[32..40].fill(0);
        assert_eq!(Request::decode(&invalid), None);
        invalid = encoded;
        invalid[40] = 3;
        assert_eq!(Request::decode(&invalid), None);
        assert_eq!(Reply::decode(&[0]), Some(Reply::NotFound));
        assert_eq!(Reply::decode(&[0, 0]), None);
        Ok(())
    }
}
