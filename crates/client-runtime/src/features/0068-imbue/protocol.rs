//! Typed imbuement requests and replies over the selected session capability.
pub use oteryn_session::CommandStatus;
pub use oteryn_session::ItemHandle;
pub use oteryn_session::imbuement;
use oteryn_session::{Session, SessionError, SessionStream};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImbueCommand(pub imbuement::ImbuementRequest);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImbueResponse {
    pub status: CommandStatus,
    pub reply: Option<imbuement::ImbuementReply>,
    /// Each offer's success percentage (capability 491); empty without the capability.
    pub success: Vec<u8>,
}

pub async fn send<S: SessionStream>(
    session: &mut Session<S>,
    command: &ImbueCommand,
) -> Result<ImbueResponse, SessionError> {
    let payload = imbuement::encode_imbuement_request(&command.0).map_err(|_| {
        SessionError::CapabilityNotSelected {
            capability: imbuement::CAPABILITY_IMBUE_V1,
        }
    })?;
    let result = session
        .gated_command(
            imbuement::CAPABILITY_IMBUE_V1,
            imbuement::COMMAND_TYPE_IMBUEMENT,
            &payload,
        )
        .await?;
    decode_reply(
        &command.0,
        &result,
        session.is_selected(imbuement::CAPABILITY_IMBUEMENT_SUCCESS_CHANCE_V1),
    )
}

/// Validate the result against the action that occupied the wire command ID.
pub fn decode_reply(
    request: &imbuement::ImbuementRequest,
    result: &oteryn_session::GatedCommandResult,
    success_selected: bool,
) -> Result<ImbueResponse, SessionError> {
    let accepted = matches!(
        result.status,
        CommandStatus::Accepted | CommandStatus::DuplicateReplay
    );
    let (reply, success) = if !accepted {
        (None, Vec::new())
    } else if success_selected {
        let (reply, success) = imbuement::decode_imbuement_reply_with_success(&result.payload)
            .map_err(|_| SessionError::SessionUnusable)?;
        (Some(reply), success)
    } else {
        let reply = imbuement::decode_imbuement_reply(&result.payload)
            .map_err(|_| SessionError::SessionUnusable)?;
        (Some(reply), Vec::new())
    };
    if let Some(reply) = &reply
        && reply.window.is_some()
            != (request.action == imbuement::ImbuementAction::Query
                && reply.result == imbuement::ImbuementResult::Ok)
    {
        return Err(SessionError::Protocol(
            oteryn_session::FoundationProtocolError::MalformedFrame,
        ));
    }
    Ok(ImbueResponse {
        status: result.status,
        reply,
        success,
    })
}
