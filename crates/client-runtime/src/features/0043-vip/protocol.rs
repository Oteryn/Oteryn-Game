//! VIP commands sent through the selected admitted session.
pub use oteryn_session::{CommandStatus, vip};
use oteryn_session::{Session, SessionError, SessionStream};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VipCommand {
    pub kind: u32,
    pub payload: Vec<u8>,
}

impl VipCommand {
    pub fn new(request: &vip::Request) -> Option<Self> {
        let (kind, payload) = vip::encode_request(request).ok()?;
        Some(Self { kind, payload })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VipResponse {
    pub status: CommandStatus,
    pub result: vip::ResultView,
}

pub async fn send<S: SessionStream>(
    session: &mut Session<S>,
    command: &VipCommand,
) -> Result<VipResponse, SessionError> {
    vip::decode_request(command.kind, &command.payload).map_err(|_| {
        SessionError::CapabilityNotSelected {
            capability: vip::CAPABILITY_VIP_V1,
        }
    })?;
    let result = session
        .gated_command(vip::CAPABILITY_VIP_V1, command.kind, &command.payload)
        .await?;
    let decoded =
        vip::decode_result(&result.payload).map_err(|_| SessionError::CapabilityNotSelected {
            capability: vip::CAPABILITY_VIP_V1,
        })?;
    Ok(VipResponse {
        status: result.status,
        result: decoded,
    })
}

/// A successful management action is followed by a fresh first page.
pub fn refresh_after(command: &VipCommand, response: &VipResponse) -> Option<VipCommand> {
    if command.kind == vip::COMMAND_TYPE_VIP_QUERY || response.result.code != 1 {
        return None;
    }
    let operation = vip::decode_request(command.kind, &command.payload)
        .ok()?
        .operation;
    if operation == vip::Operation::FriendsQuery {
        return None;
    }
    VipCommand::new(&vip::Request {
        operation: if operation.is_account() {
            vip::Operation::FriendsQuery
        } else {
            vip::Operation::Query
        },
        number: 0,
        text: String::new(),
        icon: 0,
        notify: false,
        groups: vec![],
    })
}

type VipExchangeFuture<'a, E> =
    std::pin::Pin<Box<dyn std::future::Future<Output = Result<VipResponse, E>> + Send + 'a>>;

/// Execute the Social action and its client-triggered refresh through the same exchange.
pub async fn send_with_refresh<S: Send, E>(
    session: &mut S,
    command: &VipCommand,
    mut exchange: impl for<'a> FnMut(&'a mut S, &'a VipCommand) -> VipExchangeFuture<'a, E> + Send,
) -> Result<(VipCommand, VipResponse), E> {
    let response = exchange(session, command).await?;
    if let Some(refresh) = refresh_after(command, &response) {
        let response = exchange(session, &refresh).await?;
        Ok((refresh, response))
    } else {
        Ok((command.clone(), response))
    }
}
