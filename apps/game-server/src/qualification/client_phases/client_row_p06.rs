//! P06 client replay capture: real WHEEL_ALLOCATION replies for the current-state query and a
//! stale-revision Save, with the current Wheel and Atelier frames and any available resource
//! frame that `wheel_allocation::send` collects. The consumer is `apply_result` in
//! `crates/client-ui/src/features/0148-wheel-allocation/protocol.rs`.
use super::*;
use oteryn_dev_client::native_session::{Session, SessionStream};
use oteryn_dev_client::client_runtime::wheel_allocation::{self, WheelCommand, WheelResponse};
use oteryn_protocol_oteryn::wheel;

const CORE_SLOT: usize = 20;

fn capture(name: &str, bytes: &[u8]) {
    let Some(root) = std::env::var_os("E2E_ALL_CAPTURE_DIR") else {
        return;
    };
    if let Err(error) = std::fs::write(Path::new(&root).join(name), bytes) {
        evidence(&format!("P06_CLIENT_CAPTURE_WRITE_ERROR file={name} error={error}"));
    }
}

async fn send(
    session: &mut Session<impl SessionStream>,
    capture: &impl Fn(&str, &[u8]),
    payload: Vec<u8>,
    name: &str,
) -> TestResult<(WheelResponse, wheel::WheelAllocationReply)> {
    let command = WheelCommand::new(wheel::COMMAND_TYPE_WHEEL_ALLOCATION, payload)
        .ok_or("Wheel runtime rejected the command")?;
    let response = wheel_allocation::send(session, &command).await?;
    if !matches!(
        response.status,
        CommandStatus::Accepted | CommandStatus::DuplicateReplay
    ) {
        return Err(format!("{name} status={:?}", response.status).into());
    }
    let resources = match &response.resources {
        Some(Ok(bytes)) => Some(bytes.as_slice()),
        Some(Err(status)) => {
            evidence(&format!("P06_CLIENT_RESOURCE_REFUSED operation={name} status={status:?}"));
            None
        }
        None => None,
    };
    capture(&format!("p06-{name}-receipt.bin"), &response.payload);
    for (suffix, frame) in [
        ("wheel", response.wheel.as_deref()),
        ("atelier", response.atelier.as_deref()),
        ("resources", resources),
    ] {
        if let Some(bytes) = frame {
            capture(&format!("p06-{name}-{suffix}.bin"), bytes);
        }
    }
    let current = response
        .wheel
        .as_deref()
        .ok_or("current Wheel frame absent")?;
    let current = wheel::decode_wheel_reply(current)
        .map_err(|error| format!("{name} current Wheel: {error:?}"))?;
    Ok((response, current))
}

async fn journey(clients: &SeamClients<'_>) -> TestResult<String> {
    let mut client = connect_world(clients, 0x28).await?;
    capture_journey(client.session_mut(), &capture).await
}

pub(super) async fn capture_journey(
    session: &mut Session<impl SessionStream>,
    capture: &impl Fn(&str, &[u8]),
) -> TestResult<String> {
    if !session.is_selected(wheel::CAPABILITY_WHEEL_ALLOCATION_V1) {
        return Err("admission omitted Wheel capability 148".into());
    }
    let (query, initial) = send(session, capture, vec![8, 0], "query").await?;
    if initial.refused || query.atelier.is_none() {
        return Err(format!("query refused or without Atelier frame: {initial:?}").into());
    }
    let mut points = [0; 36];
    points[CORE_SLOT] = 25;
    let mut occurrence = [0x28; 16];
    occurrence[6] = 0x70;
    occurrence[8] = 0x80;
    let payload = wheel::encode_wheel_request(&wheel::WheelAllocationRequest {
        action: 1,
        occurrence,
        expected_revision: initial.revision + 99,
        points,
        vessels: None,
    })
    .map_err(|error| format!("save encoder: {error:?}"))?;
    let (stale, after) = send(session, capture, payload, "stale").await?;
    let receipt = wheel::decode_wheel_reply(&stale.payload)
        .map_err(|error| format!("stale receipt: {error:?}"))?;
    if !receipt.refused || after != initial {
        return Err(format!("stale save was not refused unchanged: {receipt:?} {after:?}").into());
    }
    let expected = format!(
        "revision={}\nallocated={}\ncore_slot={}\nstale_refused={}\nstale_current_revision={}\n",
        initial.revision,
        initial.points.iter().map(|p| u32::from(*p)).sum::<u32>(),
        initial.points[CORE_SLOT],
        receipt.refused,
        after.revision
    );
    capture("p06-expected.txt", expected.as_bytes());
    Ok(expected.replace('\n', ";"))
}

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    match verdict::indexed_timeout(Duration::from_secs(120), verdict::observe(journey(clients))).await {
        Ok(Ok(expected)) => evidence(&format!(
            "e2e_all scenario=P06.client status=CAPTURED evidence={expected}"
        )),
        Ok(Err(error)) => evidence(&format!(
            "e2e_all scenario=P06.client status=FAIL evidence={error}"
        )),
        Err(_) => evidence("e2e_all scenario=P06.client status=FAIL evidence=timeout"),
    }
}
