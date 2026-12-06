//! N02 client replay capture: a real accepted Wheel allocation Save (and the current-state query
//! before it) for the named-build, export and import path. Client owner:
//! `apps/client/src/features/0148-wheel-allocation/presets.rs` over client-ui `settings.rs`.
//!
//! The Save writes the core slot, the replies are captured, then the original allocation is
//! restored so later rows start from the same Wheel.
use super::client_row_wheel::{capture_operation, readmit_if_needed};
use super::*;
use oteryn_dev_client::DevClientSession;
use oteryn_dev_client::native_session::{Session, SessionError, SessionStream};
use oteryn_protocol_oteryn::wheel;

const CORE_SLOT: usize = 20;

fn capture(name: &str, bytes: &[u8]) {
    let Some(root) = std::env::var_os("E2E_ALL_CAPTURE_DIR") else {
        return;
    };
    if let Err(error) = std::fs::write(Path::new(&root).join(name), bytes) {
        evidence(&format!("N02_CLIENT_CAPTURE_WRITE_ERROR file={name} error={error}"));
    }
}

fn save_request(occurrence: [u8; 16], revision: u64, points: [u16; 36]) -> TestResult<Vec<u8>> {
    Ok(wheel::encode_wheel_request(&wheel::WheelAllocationRequest {
        action: 1,
        occurrence,
        expected_revision: revision,
        points,
        vessels: None,
    })
    .map_err(|error| format!("save encoder: {error:?}"))?)
}

async fn send(
    session: &mut Session<impl SessionStream>,
    capture: &impl Fn(&str, &[u8]),
    payload: &[u8],
    name: &str,
    keep: bool,
) -> TestResult<(wheel::WheelAllocationReply, Result<(), SessionError>)> {
    let frames = capture_operation(session, "n02", name, payload, keep.then_some(capture)).await?;
    let receipt = wheel::decode_wheel_reply(&frames.receipt)
        .map_err(|error| format!("{name} receipt: {error:?}"))?;
    let current = frames.current;
    if !frames.has_atelier || (!receipt.refused && receipt != current) {
        return Err(format!("{name} frames inconsistent: {receipt:?} {current:?}").into());
    }
    Ok((receipt, frames.resources))
}

fn csv(points: &[u16; 36]) -> String {
    points.iter().map(u16::to_string).collect::<Vec<_>>().join(",")
}

async fn journey(clients: &SeamClients<'_>) -> TestResult<String> {
    capture_journey(
        async || connect_world(clients, 0xad).await,
        DevClientSession::session_mut,
        &capture,
    )
    .await
}

async fn capture_journey<C, S: SessionStream>(
    mut connect: impl AsyncFnMut() -> TestResult<C>,
    session_mut: impl Fn(&mut C) -> &mut Session<S>,
    capture: &impl Fn(&str, &[u8]),
) -> TestResult<String> {
    let mut client = connect().await?;
    let session = session_mut(&mut client);
    if !session.is_selected(wheel::CAPABILITY_WHEEL_ALLOCATION_V1) {
        return Err("admission omitted Wheel capability 148".into());
    }
    let (initial, query_resources) = send(session, capture, &[8, 0], "query", true).await?;
    query_resources?;
    if initial.refused {
        return Err(format!("query refused: {initial:?}").into());
    }
    let mut target = initial.points;
    target[CORE_SLOT] = if initial.points[CORE_SLOT] == 25 { 0 } else { 25 };
    client = readmit_if_needed(client, &session_mut, &mut connect).await?;
    let (saved, save_resources) = send(
        session_mut(&mut client),
        capture,
        &save_request(v7(0xad, 1), initial.revision, target)?,
        "save",
        true,
    )
    .await?;
    if saved.refused || saved.revision != initial.revision + 1 || saved.points != target {
        return Err(format!("save was not accepted exactly: {saved:?}").into());
    }
    let expected = format!(
        "revision={}\npoints={}\nsaved_revision={}\nsaved_points={}\n",
        initial.revision,
        csv(&initial.points),
        saved.revision,
        csv(&saved.points)
    );
    capture("n02-expected.txt", expected.as_bytes());
    // A balance read failure cannot undo the accepted save. Restore before reporting it.
    let restore: TestResult = async {
        let mut client = if save_resources.is_err() {
            drop(client);
            connect().await?
        } else {
            readmit_if_needed(client, &session_mut, &mut connect).await?
        };
        let session = session_mut(&mut client);
        let (restored, restore_resources) = send(
            session,
            capture,
            &save_request(v7(0xad, 2), saved.revision, initial.points)?,
            "restore",
            false,
        )
        .await?;
        if restored.refused || restored.revision != saved.revision + 1 || restored.points != initial.points {
            return Err(format!("restore was not confirmed: {restored:?}").into());
        }
        if session.is_usable() {
            let _ = session.logout().await;
        }
        restore_resources.map_err(Into::into)
    }
    .await;
    match (save_resources, restore) {
        (Err(error), Err(restore_error)) => {
            return Err(verdict::context(
                format!("save resource read failed: {error}; restore also failed: {restore_error}"),
                error,
            ));
        }
        (Err(error), Ok(())) => return Err(error.into()),
        (Ok(()), restore) => restore?,
    }
    Ok(format!(
        "revision={}->{}|core_slot={}->{}",
        initial.revision, saved.revision, initial.points[CORE_SLOT], saved.points[CORE_SLOT]
    ))
}

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    // The query and save may each need up to 160s for release and 20s for admission.
    let budget = Duration::from_secs(120 + 2 * 180);
    match verdict::indexed_timeout(budget, verdict::observe(journey(clients))).await {
        Ok(Ok(observed)) => evidence(&format!(
            "e2e_all scenario=N02.client status=CAPTURED evidence={observed}"
        )),
        Ok(Err(error)) => evidence(&format!(
            "e2e_all scenario=N02.client status=FAIL evidence={}",
            error.to_string().replace(' ', "_")
        )),
        Err(_) => evidence("e2e_all scenario=N02.client status=FAIL evidence=timeout"),
    }
}

#[cfg(test)]
#[path = "client_row_wheel_tests.rs"]
mod tests;
