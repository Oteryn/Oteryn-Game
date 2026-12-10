//! Typed one-click daily reward v2 commands and bounded reply decoding.
use daily_reward::{
    CAPABILITY_DAILY_REWARD_ACCESS_V1, CAPABILITY_DAILY_REWARD_V2, COMMAND_TYPE_DAILY_REWARD_CLAIM,
    COMMAND_TYPE_DAILY_REWARD_QUERY, COMMAND_TYPE_DAILY_REWARD_REMOTE_CLAIM,
    COMMAND_TYPE_DAILY_REWARD_REMOTE_QUERY, DailyRewardWall,
};
use oteryn_session::refusal_detail::{RefusalDetail, command_refusal_detail_selected};
pub use oteryn_session::{CommandStatus, daily_reward};
use oteryn_session::{GatedCommandResult, Session, SessionError, SessionStream};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DailyRewardCommand {
    Query,
    Claim,
    RemoteClaim,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DailyRewardReply {
    Wall(daily_reward::DailyRewardWall),
    Result(daily_reward::DailyRewardResult),
    RemoteWall(DailyRewardWall, daily_reward::DailyRewardAccess),
    RemoteResult(daily_reward::DailyRewardResult),
}
// The protocol disposition remains 7. Reserve the high bit for decoded client
// results so the existing reply shape and its exhaustive consumers still work.
const DECODED_CLAIM_REFUSAL: u8 = 0x80;

impl DailyRewardReply {
    pub fn claim_refusal(self) -> Option<RefusalDetail> {
        let (Self::Result(result) | Self::RemoteResult(result)) = self else {
            return None;
        };
        if result.disposition & DECODED_CLAIM_REFUSAL == 0 {
            return None;
        }
        RefusalDetail::from_wire(u64::from(result.disposition & !DECODED_CLAIM_REFUSAL))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DailyRewardResponse {
    pub status: CommandStatus,
    pub reply: Option<DailyRewardReply>,
}

pub async fn send<S: SessionStream>(
    session: &mut Session<S>,
    command: &DailyRewardCommand,
) -> Result<DailyRewardResponse, SessionError> {
    // Opening the wall also attempts the server-owned shrine interaction. The
    // server checks reach and generation; a refused USE still permits viewing.
    if *command == DailyRewardCommand::Query && session.is_selected(CAPABILITY_DAILY_REWARD_V2) {
        session
            .use_object(b"oteryn:placement/daily-reward-shrine", 0)
            .await?;
    }
    let (capability, kind) = match command {
        DailyRewardCommand::Query if session.is_selected(CAPABILITY_DAILY_REWARD_ACCESS_V1) => (
            CAPABILITY_DAILY_REWARD_ACCESS_V1,
            COMMAND_TYPE_DAILY_REWARD_REMOTE_QUERY,
        ),
        DailyRewardCommand::Query => (CAPABILITY_DAILY_REWARD_V2, COMMAND_TYPE_DAILY_REWARD_QUERY),
        DailyRewardCommand::Claim => (CAPABILITY_DAILY_REWARD_V2, COMMAND_TYPE_DAILY_REWARD_CLAIM),
        DailyRewardCommand::RemoteClaim => (
            CAPABILITY_DAILY_REWARD_ACCESS_V1,
            COMMAND_TYPE_DAILY_REWARD_REMOTE_CLAIM,
        ),
    };
    let result = session.gated_command(capability, kind, &[]).await?;
    let reply = (matches!(
        result.status,
        CommandStatus::Accepted | CommandStatus::DuplicateReplay
    ) || (*command != DailyRewardCommand::Query && !result.payload.is_empty()))
    .then(|| {
        if kind == COMMAND_TYPE_DAILY_REWARD_REMOTE_QUERY {
            let (wall, access) = DailyRewardWall::decode_remote(&result.payload)
                .map_err(|_| SessionError::SessionUnusable)?;
            Ok(DailyRewardReply::RemoteWall(wall, access))
        } else {
            decode_command_reply(*command, &result, session.selected_capabilities())
        }
    })
    .transpose()?;
    Ok(DailyRewardResponse {
        status: result.status,
        reply,
    })
}

fn decode_command_reply(
    command: DailyRewardCommand,
    result: &GatedCommandResult,
    selected: &[u32],
) -> Result<DailyRewardReply, SessionError> {
    decode_reply(command, &result.payload).or_else(|error| {
        if command == DailyRewardCommand::Query
            || !matches!(
                result.status,
                CommandStatus::Rejected | CommandStatus::DuplicateReplay
            )
            || !command_refusal_detail_selected(selected)
        {
            return Err(error);
        }
        daily_reward::decode_claim_refusal(&result.payload)
            .map(|detail| {
                let result = daily_reward::DailyRewardResult {
                    disposition: DECODED_CLAIM_REFUSAL | detail as u8,
                    transaction_id: None,
                };
                match command {
                    DailyRewardCommand::RemoteClaim => DailyRewardReply::RemoteResult(result),
                    _ => DailyRewardReply::Result(result),
                }
            })
            .map_err(|_| error)
    })
}

fn varint(bytes: &[u8], at: &mut usize) -> Result<u64, SessionError> {
    let mut value = 0_u64;
    for shift in (0..=63).step_by(7) {
        let byte = *bytes.get(*at).ok_or(SessionError::SessionUnusable)?;
        *at += 1;
        value |= u64::from(byte & 0x7f) << shift;
        if byte & 0x80 == 0 {
            return Ok(value);
        }
    }
    Err(SessionError::SessionUnusable)
}
/// Decodes the command-specific server payload using the bounded v2 contract.
pub fn decode_reply(
    command: DailyRewardCommand,
    bytes: &[u8],
) -> Result<DailyRewardReply, SessionError> {
    match command {
        // A local query can carry the unavailable result envelope on a failed wall read.
        DailyRewardCommand::Query if bytes == [8, 5] => {
            decode_result(bytes).map(DailyRewardReply::Result)
        }
        DailyRewardCommand::Query => DailyRewardWall::decode(bytes)
            .map(DailyRewardReply::Wall)
            .map_err(|_| SessionError::SessionUnusable),
        DailyRewardCommand::Claim => decode_result(bytes).map(DailyRewardReply::Result),
        DailyRewardCommand::RemoteClaim => decode_result(bytes).map(DailyRewardReply::RemoteResult),
    }
}
fn decode_result(bytes: &[u8]) -> Result<daily_reward::DailyRewardResult, SessionError> {
    if bytes.len() > daily_reward::MAX_DAILY_REWARD_RESULT_BYTES {
        return Err(SessionError::SessionUnusable);
    }
    let mut at = 0;
    if varint(bytes, &mut at)? != 8 {
        return Err(SessionError::SessionUnusable);
    }
    let disposition =
        u8::try_from(varint(bytes, &mut at)?).map_err(|_| SessionError::SessionUnusable)?;
    let transaction_id = if at == bytes.len() {
        None
    } else {
        if varint(bytes, &mut at)? != 18 || varint(bytes, &mut at)? != 16 || bytes.len() - at != 16
        {
            return Err(SessionError::SessionUnusable);
        }
        let mut id = [0; 16];
        id.copy_from_slice(&bytes[at..]);
        Some(id)
    };
    let result = daily_reward::DailyRewardResult {
        disposition,
        transaction_id,
    };
    result.encode().map_err(|_| SessionError::SessionUnusable)?;
    Ok(result)
}

#[cfg(test)]
mod claim_detail_tests {
    use super::*;

    #[test]
    fn daily_claim_detail_requires_a_refused_claim_and_capability() {
        let selected = [66, 744];
        for command in [DailyRewardCommand::Claim, DailyRewardCommand::RemoteClaim] {
            for detail in [
                RefusalDetail::PendingAction,
                RefusalDetail::NoPlayerControl,
                RefusalDetail::ContentUnavailable,
                RefusalDetail::AuthorityChanged,
            ] {
                let mut result = GatedCommandResult {
                    command_id: 1,
                    server_sequence: 1,
                    status: CommandStatus::Rejected,
                    payload: vec![8, 7, 120, detail as u8],
                };
                assert_eq!(
                    decode_command_reply(command, &result, &selected)
                        .ok()
                        .and_then(DailyRewardReply::claim_refusal),
                    Some(detail)
                );
                assert!(decode_command_reply(command, &result, &[66]).is_err());
                result.status = CommandStatus::DuplicateReplay;
                assert_eq!(
                    decode_command_reply(command, &result, &selected)
                        .ok()
                        .and_then(DailyRewardReply::claim_refusal),
                    Some(detail)
                );
                result.status = CommandStatus::Accepted;
                assert!(decode_command_reply(command, &result, &selected).is_err());
                result.payload[1] = 2;
                result.status = CommandStatus::Rejected;
                assert!(decode_command_reply(command, &result, &selected).is_err());
            }
        }
    }
}
