use super::{CommandStatus, SeamClients, TestResult, client_row_i12};
use oteryn_dev_client::native_session::{GatedCommandResult, Session, SessionError, SessionStream};
use oteryn_protocol_oteryn::{atelier, wheel};
use tokio::net::TcpStream;
use tokio_rustls::client::TlsStream;

#[path = "wheel_capture_stream.rs"]
mod wheel_capture_stream;
pub(super) use wheel_capture_stream::CaptureStream;
use wheel_capture_stream::FrameBoundaryEof;

pub(super) const WHEEL_QUERY: &[u8] = &[8, 0];

pub(super) async fn connect_capture_session(
    clients: &SeamClients<'_>,
    tag: u8,
    supported: &[u32],
) -> TestResult<Session<CaptureStream<TlsStream<TcpStream>>>> {
    client_row_i12::connect_for_capture(clients, tag, 1, supported, CaptureStream::new).await
}

pub(super) fn capture_capabilities() -> Vec<u32> {
    // The capture replays start with the v1 Atelier panel.
    oteryn_dev_client::CLIENT_SUPPORTED_CAPABILITIES
        .iter()
        .copied()
        .filter(|&capability| capability != atelier::v2::CAPABILITY_GEM_ATELIER_V2)
        .collect()
}

fn accepted(status: CommandStatus) -> bool {
    matches!(
        status,
        CommandStatus::Accepted | CommandStatus::DuplicateReplay
    )
}

pub(super) async fn send_wheel(
    session: &mut Session<impl SessionStream>,
    name: &str,
    payload: &[u8],
) -> TestResult<Vec<u8>> {
    send_wheel_command(session, name, wheel::COMMAND_TYPE_WHEEL_ALLOCATION, payload).await
}

pub(super) async fn send_wheel_command(
    session: &mut Session<impl SessionStream>,
    name: &str,
    kind: u32,
    payload: &[u8],
) -> TestResult<Vec<u8>> {
    let result = session
        .gated_command(wheel::CAPABILITY_WHEEL_ALLOCATION_V1, kind, payload)
        .await?;
    if !accepted(result.status) {
        return Err(format!("{name} status={:?}", result.status).into());
    }
    Ok(result.payload)
}

pub(super) enum ResourceRead {
    Balances(Vec<u8>),
    Refused(CommandStatus),
    Disconnected,
}

fn classify_resource_read(
    result: Result<GatedCommandResult, SessionError>,
) -> Result<ResourceRead, SessionError> {
    match result {
        Ok(result) if accepted(result.status) => Ok(ResourceRead::Balances(result.payload)),
        Ok(result) => Ok(ResourceRead::Refused(result.status)),
        Err(SessionError::Io(error))
            if error
                .get_ref()
                .is_some_and(|source| source.is::<FrameBoundaryEof>()) =>
        {
            Ok(ResourceRead::Disconnected)
        }
        Err(error) => Err(error),
    }
}

pub(super) struct WheelCapture<'a> {
    pub(super) row: &'static str,
    pub(super) write: &'a dyn Fn(&str, &[u8]) -> TestResult,
    pub(super) diagnostic: &'a dyn Fn(&str),
}

impl WheelCapture<'_> {
    pub(super) async fn followups(
        &self,
        session: &mut Session<impl SessionStream>,
        name: &str,
        receipt: &[u8],
    ) -> TestResult<(wheel::WheelAllocationReply, Vec<u8>)> {
        (self.write)(&format!("{}-{name}-receipt.bin", self.row), receipt)?;
        let current = send_wheel(session, &format!("{name} current Wheel"), WHEEL_QUERY).await?;
        (self.write)(&format!("{}-{name}-wheel.bin", self.row), &current)?;
        let current = wheel::decode_wheel_reply(&current)
            .map_err(|error| format!("{name} current Wheel: {error:?}"))?;
        let atelier = self.atelier(session, name, true).await?;
        Ok((current, atelier))
    }

    pub(super) async fn atelier(
        &self,
        session: &mut Session<impl SessionStream>,
        name: &str,
        keep: bool,
    ) -> TestResult<Vec<u8>> {
        let atelier = session
            .gated_command(
                wheel::CAPABILITY_WHEEL_ALLOCATION_V1,
                atelier::COMMAND_TYPE_ATELIER_QUERY,
                &[],
            )
            .await?;
        if !accepted(atelier.status) {
            return Err(format!("{name} current Atelier status={:?}", atelier.status).into());
        }
        if keep {
            (self.write)(
                &format!("{}-{name}-atelier.bin", self.row),
                &atelier.payload,
            )?;
        }
        Ok(atelier.payload)
    }

    pub(super) async fn resources(
        &self,
        session: &mut Session<impl SessionStream>,
        name: &str,
        keep: bool,
    ) -> TestResult<Option<ResourceRead>> {
        if !session.is_selected(atelier::resources::CAPABILITY_ATELIER_RESOURCES_V1) {
            return Ok(None);
        }
        let result = session
            .gated_command(
                atelier::resources::CAPABILITY_ATELIER_RESOURCES_V1,
                atelier::resources::COMMAND_TYPE_ATELIER_RESOURCES_QUERY,
                &atelier::resources::encode_query(),
            )
            .await;
        let read = classify_resource_read(result)?;
        match &read {
            ResourceRead::Balances(bytes) => {
                if keep {
                    (self.write)(&format!("{}-{name}-resources.bin", self.row), bytes)?;
                }
            }
            ResourceRead::Refused(status) => (self.diagnostic)(&format!(
                "{}_CLIENT_RESOURCE_REFUSED operation={name} status={status:?}",
                self.row.to_ascii_uppercase()
            )),
            ResourceRead::Disconnected => (self.diagnostic)(&format!(
                "{}_CLIENT_RESOURCE_DISCONNECTED operation={name} error={FrameBoundaryEof}",
                self.row.to_ascii_uppercase()
            )),
        }
        Ok(Some(read))
    }
}

pub(super) async fn readmit_if_needed<C, S: SessionStream>(
    mut client: C,
    session_mut: &impl Fn(&mut C) -> &mut Session<S>,
    connect: &mut impl AsyncFnMut() -> TestResult<C>,
) -> TestResult<C> {
    if session_mut(&mut client).is_usable() {
        return Ok(client);
    }
    drop(client);
    connect().await
}
