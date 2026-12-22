//! P07 client replay capture: the real Atelier current-state frames (gems, quotes, resource
//! balances) and a stale-revision Reveal refusal. The consumer is `apply_result` in
//! `crates/client-ui/src/features/0148-wheel-allocation/protocol.rs`.
use super::client_row_wheel::{
    ResourceRead, WHEEL_QUERY, WheelCapture, capture_capabilities, connect_capture_session,
    send_wheel_command,
};
use super::*;
use oteryn_dev_client::native_session::{Session, SessionStream};
use oteryn_protocol_oteryn::{atelier, wheel};

fn capture(name: &str, bytes: &[u8]) {
    let Some(root) = std::env::var_os("E2E_ALL_CAPTURE_DIR") else {
        return;
    };
    if let Err(error) = std::fs::write(Path::new(&root).join(name), bytes) {
        evidence(&format!(
            "P07_CLIENT_CAPTURE_WRITE_ERROR file={name} error={error}"
        ));
    }
}

async fn send(
    frames: &WheelCapture<'_>,
    session: &mut Session<impl SessionStream>,
    kind: u32,
    payload: &[u8],
    name: &str,
) -> TestResult<(Vec<u8>, atelier::AtelierReply, Option<Vec<u8>>)> {
    let receipt = send_wheel_command(session, name, kind, payload).await?;
    let (_, current) = frames.followups(session, name, &receipt).await?;
    // The runtime preserves mutation receipts by discarding failed refreshes.
    // Qualification captures the receipt first, then handles the original resource result.
    let resources = match frames.resources(session, name, true).await? {
        Some(ResourceRead::Balances(bytes)) => Some(bytes),
        Some(ResourceRead::Refused(status)) => {
            return Err(format!("{name} resource frame status={status:?}").into());
        }
        Some(ResourceRead::Disconnected) | None => None,
    };
    let current = atelier::decode_reply(&current)
        .map_err(|error| format!("{name} current Atelier: {error:?}"))?;
    Ok((receipt, current, resources))
}

async fn journey(clients: &SeamClients<'_>) -> TestResult<String> {
    let supported = capture_capabilities();
    let mut session = connect_capture_session(clients, 0x29, &supported).await?;
    let expected = capture_journey(
        &mut session,
        &|name, bytes| {
            capture(name, bytes);
            Ok(())
        },
        &evidence,
    )
    .await?;
    super::harness_support::asserted_session_logout(&mut session, clients.url).await?;
    Ok(expected)
}

pub(super) async fn capture_journey(
    session: &mut Session<impl SessionStream>,
    capture: &impl Fn(&str, &[u8]) -> TestResult,
    diagnostic: &impl Fn(&str),
) -> TestResult<String> {
    if !session.is_selected(wheel::CAPABILITY_WHEEL_ALLOCATION_V1) {
        return Err("admission omitted Atelier capability 148".into());
    }
    let frames = WheelCapture {
        row: "p07",
        write: capture,
        diagnostic,
    };
    let (_, initial, balances) = send(
        &frames,
        session,
        wheel::COMMAND_TYPE_WHEEL_ALLOCATION,
        WHEEL_QUERY,
        "query",
    )
    .await?;
    if initial.refused {
        return Err(format!("Atelier query refused: {initial:?}").into());
    }
    let balances = balances.ok_or("resource balance frame absent")?;
    let balances = atelier::resources::decode_reply(&balances)
        .map_err(|error| format!("query resource balance frame malformed: {error:?}"))?;
    let mut occurrence = [0x29; 16];
    occurrence[6] = 0x70;
    occurrence[8] = 0x80;
    let payload = atelier::encode_mutate(&atelier::MutateRequest {
        occurrence,
        expected_revision: initial.revision + 99,
        mutation: atelier::Mutation::Reveal { quality: 0 },
    })
    .map_err(|error| format!("reveal encoder: {error:?}"))?;
    let (receipt, after, _) = send(
        &frames,
        session,
        atelier::COMMAND_TYPE_ATELIER_MUTATE,
        &payload,
        "stale",
    )
    .await?;
    let receipt =
        atelier::decode_reply(&receipt).map_err(|error| format!("stale receipt: {error:?}"))?;
    if !receipt.refused || after != initial {
        return Err(format!("stale Reveal was not refused unchanged: {receipt:?}").into());
    }
    let quote = initial.quality_quotes.first();
    let expected = format!(
        "revision={}\ngems={}\ngrades={}\nreveal_gold_q0={}\ncarried_gold={}\nstale_refused={}\nstale_current_revision={}\n",
        initial.revision,
        initial.gems.len(),
        initial.grades.len(),
        quote.map_or(0, |q| q.reveal_gold),
        balances.carried_gold,
        receipt.refused,
        after.revision
    );
    capture("p07-expected.txt", expected.as_bytes())?;
    Ok(expected.replace('\n', ";"))
}

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    match verdict::indexed_timeout(Duration::from_secs(120), verdict::observe(journey(clients)))
        .await
    {
        Ok(Ok(expected)) => evidence(&format!(
            "e2e_all scenario=P07.client status=CAPTURED evidence={expected}"
        )),
        Ok(Err(error)) => evidence(&format!(
            "e2e_all scenario=P07.client status=FAIL evidence={error}"
        )),
        Err(_) => evidence("e2e_all scenario=P07.client status=FAIL evidence=timeout"),
    }
}

#[test]
fn node_boot_codec_atelier_v1_capture_requests_v1_refresh() {
    let supported = capture_capabilities();
    assert!(supported.contains(&wheel::CAPABILITY_WHEEL_ALLOCATION_V1));
    assert!(supported.contains(&atelier::resources::CAPABILITY_ATELIER_RESOURCES_V1));
    assert!(!supported.contains(&atelier::v2::CAPABILITY_GEM_ATELIER_V2));
}
