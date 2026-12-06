use super::{CommandStatus, TestResult};
use oteryn_dev_client::native_session::{Session, SessionError, SessionStream};
use oteryn_protocol_oteryn::{atelier, wheel};
use std::io::ErrorKind;

pub(super) const WHEEL_QUERY: &[u8] = &[8, 0];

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
    let result = session
        .gated_command(
            wheel::CAPABILITY_WHEEL_ALLOCATION_V1,
            wheel::COMMAND_TYPE_WHEEL_ALLOCATION,
            payload,
        )
        .await?;
    if !accepted(result.status) {
        return Err(format!("{name} status={:?}", result.status).into());
    }
    Ok(result.payload)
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
    ) -> TestResult<wheel::WheelAllocationReply> {
        (self.write)(&format!("{}-{name}-receipt.bin", self.row), receipt)?;
        let current = send_wheel(session, &format!("{name} current Wheel"), WHEEL_QUERY).await?;
        (self.write)(&format!("{}-{name}-wheel.bin", self.row), &current)?;
        let current = wheel::decode_wheel_reply(&current)
            .map_err(|error| format!("{name} current Wheel: {error:?}"))?;
        self.atelier(session, name, true).await?;
        Ok(current)
    }

    pub(super) async fn atelier(
        &self,
        session: &mut Session<impl SessionStream>,
        name: &str,
        keep: bool,
    ) -> TestResult {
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
        Ok(())
    }

    pub(super) async fn resources(
        &self,
        session: &mut Session<impl SessionStream>,
        name: &str,
        keep: bool,
    ) -> TestResult {
        if !session.is_selected(atelier::resources::CAPABILITY_ATELIER_RESOURCES_V1) {
            return Ok(());
        }
        match session
            .gated_command(
                atelier::resources::CAPABILITY_ATELIER_RESOURCES_V1,
                atelier::resources::COMMAND_TYPE_ATELIER_RESOURCES_QUERY,
                &atelier::resources::encode_query(),
            )
            .await
        {
            Ok(result) if accepted(result.status) => {
                if keep {
                    (self.write)(
                        &format!("{}-{name}-resources.bin", self.row),
                        &result.payload,
                    )?;
                }
            }
            Ok(result) => (self.diagnostic)(&format!(
                "{}_CLIENT_RESOURCE_REFUSED operation={name} status={:?}",
                self.row.to_ascii_uppercase(),
                result.status
            )),
            Err(SessionError::Io(error))
                if matches!(
                    error.kind(),
                    ErrorKind::UnexpectedEof
                        | ErrorKind::ConnectionReset
                        | ErrorKind::ConnectionAborted
                        | ErrorKind::BrokenPipe
                        | ErrorKind::NotConnected
                ) =>
            {
                (self.diagnostic)(&format!(
                    "{}_CLIENT_RESOURCE_DISCONNECTED operation={name} error={error}",
                    self.row.to_ascii_uppercase()
                ));
            }
            Err(error) => return Err(error.into()),
        }
        Ok(())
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
