//! P06 client replay capture: real WHEEL_ALLOCATION replies for the current-state query and a
//! stale-revision Save, with the current Wheel and Atelier frames and any available resource
//! frame from the optional balance read. The consumer is `apply_result` in
//! `crates/client-ui/src/features/0148-wheel-allocation/protocol.rs`.
use super::client_row_wheel::{
    WHEEL_QUERY, WheelCapture, capture_capabilities, connect_capture_session, readmit_if_needed,
    send_wheel,
};
use super::*;
use oteryn_dev_client::native_session::{Session, SessionStream};
use oteryn_protocol_oteryn::wheel;

const CORE_SLOT: usize = 20;

fn capture(name: &str, bytes: &[u8]) -> TestResult {
    let Some(root) = std::env::var_os("E2E_ALL_CAPTURE_DIR") else {
        return Ok(());
    };
    std::fs::write(Path::new(&root).join(name), bytes)
        .map_err(|error| verdict::context(format!("could not capture {name}: {error}"), error))
}

async fn journey(clients: &SeamClients<'_>) -> TestResult<String> {
    let (mut session, expected) = capture_journey(
        async |supported: &[u32]| connect_capture_session(clients, 0x28, supported).await,
        |session| session,
        &capture,
        &evidence,
    )
    .await?;
    super::harness_support::asserted_session_logout(&mut session, clients.url).await?;
    Ok(expected)
}

pub(super) async fn capture_journey<C, S: SessionStream>(
    mut admit: impl AsyncFnMut(&[u32]) -> TestResult<C>,
    session_mut: impl Fn(&mut C) -> &mut Session<S>,
    capture: &impl Fn(&str, &[u8]) -> TestResult,
    diagnostic: &impl Fn(&str),
) -> TestResult<(C, String)> {
    let supported = capture_capabilities();
    let mut connect = async || admit(&supported).await;
    let frames = WheelCapture {
        row: "p06",
        write: capture,
        diagnostic,
    };
    let mut client = connect().await?;
    let session = session_mut(&mut client);
    if !session.is_selected(wheel::CAPABILITY_WHEEL_ALLOCATION_V1) {
        return Err("admission omitted Wheel capability 148".into());
    }
    let query = send_wheel(session, "query", WHEEL_QUERY).await?;
    let (initial, _) = frames.followups(session, "query", &query).await?;
    frames.resources(session, "query", true).await?;
    if initial.refused {
        return Err(format!("query refused: {initial:?}").into());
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
    client = readmit_if_needed(client, &session_mut, &mut connect).await?;
    let session = session_mut(&mut client);
    let stale = send_wheel(session, "stale", &payload).await?;
    let (after, _) = frames.followups(session, "stale", &stale).await?;
    frames.resources(session, "stale", true).await?;
    let receipt =
        wheel::decode_wheel_reply(&stale).map_err(|error| format!("stale receipt: {error:?}"))?;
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
    capture("p06-expected.txt", expected.as_bytes())?;
    Ok((client, expected.replace('\n', ";")))
}

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    // The query may need up to 160s for release and 20s for admission before the stale save.
    let budget = Duration::from_secs(120 + 180);
    match verdict::indexed_timeout(budget, verdict::observe(journey(clients))).await {
        Ok(Ok(expected)) => evidence(&format!(
            "e2e_all scenario=P06.client status=CAPTURED evidence={expected}"
        )),
        Ok(Err(error)) => evidence(&format!(
            "e2e_all scenario=P06.client status=FAIL evidence={error}"
        )),
        Err(_) => evidence("e2e_all scenario=P06.client status=FAIL evidence=timeout"),
    }
}
