//! P06 client replay capture: real WHEEL_ALLOCATION replies for the current-state query and a
//! stale-revision Save, with the current Wheel and Atelier frames and any available resource
//! frame from the optional balance read. The consumer is `apply_result` in
//! `crates/client-ui/src/features/0148-wheel-allocation/protocol.rs`.
use super::client_row_wheel::{capture_operation, readmit_if_needed};
use super::*;
use oteryn_dev_client::DevClientSession;
use oteryn_dev_client::native_session::{Session, SessionStream};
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

async fn journey(clients: &SeamClients<'_>) -> TestResult<String> {
    capture_journey(
        async || connect_world(clients, 0x28).await,
        DevClientSession::session_mut,
        &capture,
    )
    .await
}

pub(super) async fn capture_journey<C, S: SessionStream>(
    mut connect: impl AsyncFnMut() -> TestResult<C>,
    session_mut: impl Fn(&mut C) -> &mut Session<S>,
    capture: &impl Fn(&str, &[u8]),
) -> TestResult<String> {
    let mut client = connect().await?;
    let session = session_mut(&mut client);
    if !session.is_selected(wheel::CAPABILITY_WHEEL_ALLOCATION_V1) {
        return Err("admission omitted Wheel capability 148".into());
    }
    let query = capture_operation(session, "p06", "query", &[8, 0], Some(capture)).await?;
    query.resources?;
    let initial = query.current;
    if initial.refused || !query.has_atelier {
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
    client = readmit_if_needed(client, &session_mut, &mut connect).await?;
    let stale = capture_operation(session_mut(&mut client), "p06", "stale", &payload, Some(capture))
        .await?;
    stale.resources?;
    let after = stale.current;
    let receipt = wheel::decode_wheel_reply(&stale.receipt)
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
