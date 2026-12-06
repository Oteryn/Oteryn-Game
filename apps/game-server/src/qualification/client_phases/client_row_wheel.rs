use super::{CommandStatus, TestResult, evidence};
use oteryn_dev_client::native_session::{Session, SessionStream};
use oteryn_protocol_oteryn::{atelier, wheel};

pub(super) struct WheelFrames {
    pub(super) receipt: Vec<u8>,
    pub(super) current: wheel::WheelAllocationReply,
    pub(super) has_atelier: bool,
}

fn accepted(status: CommandStatus) -> bool {
    matches!(
        status,
        CommandStatus::Accepted | CommandStatus::DuplicateReplay
    )
}

pub(super) async fn capture_operation(
    session: &mut Session<impl SessionStream>,
    row: &str,
    name: &str,
    payload: &[u8],
    capture: Option<&impl Fn(&str, &[u8])>,
) -> TestResult<WheelFrames> {
    let capture_frame = |suffix: &str, bytes: &[u8]| {
        if let Some(capture) = capture {
            capture(&format!("{row}-{name}-{suffix}.bin"), bytes);
        }
    };
    let receipt = session
        .gated_command(
            wheel::CAPABILITY_WHEEL_ALLOCATION_V1,
            wheel::COMMAND_TYPE_WHEEL_ALLOCATION,
            payload,
        )
        .await?;
    if !accepted(receipt.status) {
        return Err(format!("{name} status={:?}", receipt.status).into());
    }
    capture_frame("receipt", &receipt.payload);
    let current = session
        .gated_command(
            wheel::CAPABILITY_WHEEL_ALLOCATION_V1,
            wheel::COMMAND_TYPE_WHEEL_ALLOCATION,
            &[8, 0],
        )
        .await?;
    if !accepted(current.status) {
        return Err(format!("{name} current Wheel status={:?}", current.status).into());
    }
    capture_frame("wheel", &current.payload);
    let atelier = if session.is_selected(atelier::v2::CAPABILITY_GEM_ATELIER_V2) {
        session
            .gated_command(
                atelier::v2::CAPABILITY_GEM_ATELIER_V2,
                atelier::v2::COMMAND_TYPE_ATELIER_V2_QUERY,
                &atelier::v2::encode_query(),
            )
            .await?
    } else {
        session
            .gated_command(
                wheel::CAPABILITY_WHEEL_ALLOCATION_V1,
                atelier::COMMAND_TYPE_ATELIER_QUERY,
                &[],
            )
            .await?
    };
    let has_atelier = accepted(atelier.status);
    if has_atelier {
        capture_frame("atelier", &atelier.payload);
    }
    let current = wheel::decode_wheel_reply(&current.payload)
        .map_err(|error| format!("{name} current Wheel: {error:?}"))?;

    // The optional balance read can close the connection after these frames are captured.
    if session.is_selected(atelier::resources::CAPABILITY_ATELIER_RESOURCES_V1) {
        match session
            .gated_command(
                atelier::resources::CAPABILITY_ATELIER_RESOURCES_V1,
                atelier::resources::COMMAND_TYPE_ATELIER_RESOURCES_QUERY,
                &atelier::resources::encode_query(),
            )
            .await
        {
            Ok(result) if accepted(result.status) => capture_frame("resources", &result.payload),
            Ok(result) => evidence(&format!(
                "{}_CLIENT_RESOURCE_REFUSED operation={name} status={:?}",
                row.to_ascii_uppercase(),
                result.status
            )),
            Err(error) if !session.is_usable() => evidence(&format!(
                "{}_CLIENT_RESOURCE_DISCONNECTED operation={name} error={error}",
                row.to_ascii_uppercase()
            )),
            Err(error) => return Err(error.into()),
        }
    }
    Ok(WheelFrames {
        receipt: receipt.payload,
        current,
        has_atelier,
    })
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
