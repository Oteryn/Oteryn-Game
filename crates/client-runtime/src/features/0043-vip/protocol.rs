//! VIP commands sent through the selected admitted session.
pub use oteryn_session::{CommandStatus, vip};
use oteryn_session::{Session, SessionError, SessionStream};

const RATE_LIMITED: u8 = 8;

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

impl VipResponse {
    /// A VIP rate-limit refusal reports zero when no retry delay was sent.
    pub fn rate_limit_wait(&self) -> Option<u8> {
        (self.result.code == RATE_LIMITED).then_some(self.result.wait)
    }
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
    let decoded = if result.status == CommandStatus::Rejected && result.payload.is_empty() {
        // The transport rate limiter supplies no list revision, view, or retry delay.
        vip::ResultView {
            code: RATE_LIMITED,
            revision: 0,
            number: 0,
            wait: 0,
            view: String::new(),
        }
    } else {
        vip::decode_result(&result.payload).map_err(|_| SessionError::CapabilityNotSelected {
            capability: vip::CAPABILITY_VIP_V1,
        })?
    };
    Ok(VipResponse {
        status: result.status,
        result: decoded,
    })
}
