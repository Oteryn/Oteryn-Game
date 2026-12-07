//! Task Board commands and decoded server-owned views.
pub use oteryn_session::{CommandStatus, task_board};
use oteryn_session::{Session, SessionError, SessionStream};

pub async fn send_full<S: SessionStream>(
    session: &mut Session<S>,
    request: &task_board::full::Request,
) -> Result<task_board::full::Reply, SessionError> {
    let payload =
        task_board::full::encode_request(request).map_err(|_| SessionError::SessionUnusable)?;
    let result = session
        .gated_command(
            task_board::CAPABILITY_TASK_BOARD_V1,
            task_board::COMMAND_TYPE_TASK_BOARD,
            &payload,
        )
        .await?;
    if !matches!(
        result.status,
        CommandStatus::Accepted | CommandStatus::DuplicateReplay
    ) {
        return Err(SessionError::SessionUnusable);
    }
    decode_full_reply(&result.payload, session.selected_capabilities())
}

/// Decode a full board using the receiving session's negotiated capabilities.
pub fn decode_full_reply(
    payload: &[u8],
    selected_capabilities: &[u32],
) -> Result<task_board::full::Reply, SessionError> {
    use task_board::full;
    full::decode_reply_with_extensions(
        payload,
        selected_capabilities.contains(&full::CAPABILITY_TASK_BOARD_MARKERS_V1),
        selected_capabilities.contains(&full::CAPABILITY_TASK_BOARD_DAILY_BOUNTY_CLAIMED_V1),
    )
    .map(|(reply, _)| reply)
    .map_err(|_| SessionError::SessionUnusable)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaskBoardCommand(pub task_board::TaskBoardRequest);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaskBoardResponse {
    pub status: CommandStatus,
    pub reply: Option<task_board::TaskBoardReply>,
}

pub async fn send<S: SessionStream>(
    session: &mut Session<S>,
    command: &TaskBoardCommand,
) -> Result<TaskBoardResponse, SessionError> {
    let payload = task_board::encode_task_board_request(&command.0).map_err(|_| {
        SessionError::CapabilityNotSelected {
            capability: task_board::CAPABILITY_TASK_BOARD_V1,
        }
    })?;
    let result = session
        .gated_command(
            task_board::CAPABILITY_TASK_BOARD_V1,
            task_board::COMMAND_TYPE_TASK_BOARD,
            &payload,
        )
        .await?;
    let reply = if result.status == CommandStatus::Rejected && result.payload.is_empty() {
        None
    } else {
        Some(
            task_board::decode_task_board_reply(&result.payload)
                .map_err(|_| SessionError::SessionUnusable)?,
        )
    };
    Ok(TaskBoardResponse {
        status: result.status,
        reply,
    })
}

#[cfg(test)]
#[path = "tests/markers.rs"]
mod tests;
