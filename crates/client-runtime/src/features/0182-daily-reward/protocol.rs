//! Typed one-click daily reward v2 commands and bounded reply decoding.
use daily_reward::{
    CAPABILITY_DAILY_REWARD_ACCESS_V1, CAPABILITY_DAILY_REWARD_V2, COMMAND_TYPE_DAILY_REWARD_CLAIM,
    COMMAND_TYPE_DAILY_REWARD_QUERY, COMMAND_TYPE_DAILY_REWARD_REMOTE_CLAIM,
    COMMAND_TYPE_DAILY_REWARD_REMOTE_QUERY, DailyRewardWall,
};
pub use oteryn_session::{CommandStatus, daily_reward};
use oteryn_session::{Session, SessionError, SessionStream};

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
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DailyRewardResponse {
    pub status: CommandStatus,
    pub reply: Option<DailyRewardReply>,
}

pub async fn send<S: SessionStream>(
    session: &mut Session<S>,
    command: &DailyRewardCommand,
) -> Result<DailyRewardResponse, SessionError> {
    let (shrine, result) = send_frame(session, command).await?;
    let remote_query = *command == DailyRewardCommand::Query
        && session.is_selected(CAPABILITY_DAILY_REWARD_ACCESS_V1);
    let reply = (matches!(
        result.status,
        CommandStatus::Accepted | CommandStatus::DuplicateReplay
    ) || (*command != DailyRewardCommand::Query && !result.payload.is_empty()))
    .then(|| {
        if remote_query {
            let (wall, access) = DailyRewardWall::decode_remote(&result.payload)
                .map_err(|_| SessionError::SessionUnusable)?;
            Ok(DailyRewardReply::RemoteWall(wall, access))
        } else {
            decode_reply(*command, &result.payload)
        }
    })
    .transpose()?;
    if matches!(reply, Some(DailyRewardReply::Wall(wall)) if wall.claim_enabled)
        && !shrine.is_some_and(|outcome| {
            outcome.status == CommandStatus::Accepted
                && outcome.disposition
                    == oteryn_session::world_context::world_object::UseDisposition::Committed
        })
    {
        return Err(SessionError::SessionUnusable);
    }
    Ok(DailyRewardResponse {
        status: result.status,
        reply,
    })
}

pub async fn send_frame<S: SessionStream>(
    session: &mut Session<S>,
    command: &DailyRewardCommand,
) -> Result<
    (
        Option<oteryn_session::UseOutcome>,
        oteryn_session::GatedCommandResult,
    ),
    SessionError,
> {
    // Opening the wall also attempts the server-owned shrine interaction. The
    // server checks reach and generation; a refused USE still permits viewing.
    let shrine = if *command == DailyRewardCommand::Query
        && session.is_selected(CAPABILITY_DAILY_REWARD_V2)
    {
        Some(
            session
                .use_object(b"oteryn:placement/daily-reward-shrine", 0)
                .await?,
        )
    } else {
        None
    };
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
    Ok((shrine, session.gated_command(capability, kind, &[]).await?))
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
