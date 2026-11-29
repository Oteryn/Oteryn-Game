//! G22 Store browse, Platform balance and popularity readback (command 6118).
//! A disposable Platform wallet funds real purchases, followed by a fresh-session readback.

use super::*;
use oteryn_dev_client::{DevClientSession, native_session::GatedCommandResult};
use oteryn_protocol_oteryn::COMMAND_BUSY_REFUSAL;
use oteryn_protocol_oteryn::CommandStatus;
use oteryn_protocol_oteryn::store::browse as wire;

#[path = "g22_store_browse.rs"]
mod g22_store_browse;
#[path = "g22_store_disconnect.rs"]
mod g22_store_disconnect;

pub(super) async fn run_packet(clients: &SeamClients<'_>, capture: Option<&Path>) -> bool {
    let started = std::time::Instant::now();
    let result = verdict::indexed_timeout(
        Duration::from_secs(90),
        verdict::observe(journey(clients, capture)),
    )
    .await;
    let (status, detail) = match result {
        Ok(Ok(())) => ("PASS", "store-browse-and-popularity-validated".to_owned()),
        Ok(Err(error)) => ("FAIL", compact(&error.to_string())),
        Err(_) => ("FAIL", "step=journey-observed=timeout".to_owned()),
    };
    evidence(&format!(
        "e2e_all scenario=G22.full status={status} seconds={:.3} evidence={detail}",
        started.elapsed().as_secs_f64()
    ));
    status == "PASS"
}

pub(super) async fn capture_disconnect(clients: &SeamClients<'_>, root: &Path) -> TestResult {
    let expected = g22_store_browse::Expected::load()?;
    g22_store_disconnect::run(clients, &expected, Some(root), false).await
}

pub(super) fn compact(value: &str) -> String {
    let joined = value.split_whitespace().collect::<Vec<_>>().join("-");
    joined.chars().take(400).collect()
}

fn gate(client: &DevClientSession, capability: u32) -> TestResult {
    if client.selected_capabilities().contains(&capability) {
        return Ok(());
    }
    Err(format!(
        "step=admit observed=capability-{capability}-not-selected needed=capability-{capability}-selected"
    )
    .into())
}

async fn send(
    client: &mut DevClientSession,
    capability: u32,
    command: u32,
    payload: &[u8],
) -> TestResult<(CommandStatus, Vec<u8>)> {
    let reply = send_reply(client, capability, command, payload).await?;
    Ok((reply.status, reply.payload))
}

async fn send_reply(
    client: &mut DevClientSession,
    capability: u32,
    command: u32,
    payload: &[u8],
) -> TestResult<GatedCommandResult> {
    Ok(send_reply_with_frame(client, capability, command, payload)
        .await?
        .0)
}

async fn send_reply_with_frame(
    client: &mut DevClientSession,
    capability: u32,
    command: u32,
    payload: &[u8],
) -> TestResult<(GatedCommandResult, Vec<u8>)> {
    gate(client, capability)?;
    let trace = trace(client);
    let (reply, frame) = client
        .session_mut()
        .gated_command_with_frame(capability, command, payload)
        .await?;
    if reply.status == CommandStatus::Rejected {
        let kind = if busy(&reply) {
            "G22_BUSY"
        } else {
            "G22_REFUSAL"
        };
        log_reply(kind, command, 1, &reply, &frame, &trace);
        if busy(&reply) {
            print_store_server_lines(&trace).await;
            return Err(
                format!("Store command {command} refused Busy on its first attempt").into(),
            );
        }
    }
    client.service_liveness(Duration::from_millis(50)).await?;
    if reply.status == CommandStatus::Rejected && reply.payload.is_empty() {
        return Err(
            format!("Store command {command} returned Rejected with an empty payload").into(),
        );
    }
    Ok((reply, frame))
}

fn busy(reply: &GatedCommandResult) -> bool {
    reply.status == CommandStatus::Rejected && reply.payload == COMMAND_BUSY_REFUSAL
}

fn log_reply(
    kind: &str,
    command: u32,
    attempt: usize,
    reply: &GatedCommandResult,
    frame: &[u8],
    trace: &str,
) {
    use std::fmt::Write;
    let mut hex = String::new();
    for byte in frame {
        let _ = write!(hex, "{byte:02x}");
    }
    evidence(&format!(
        "{kind} trace={trace} command={command} attempt={attempt} command_id={} server_sequence={} status={:?} payload={:02x?} frame={hex}",
        reply.command_id, reply.server_sequence, reply.status, reply.payload
    ));
}

fn trace(client: &mut DevClientSession) -> String {
    client.session_mut().connection_trace().map_or_else(
        || "unobserved".to_owned(),
        |bytes| sqlx::types::Uuid::from_bytes(bytes).to_string(),
    )
}

async fn print_store_server_lines(trace: &str) {
    use tokio::io::AsyncBufReadExt;

    let Some(path) = std::env::var_os("NODE_BOOT_ASSERTED_LOGOUT_LOG") else {
        return;
    };
    let Ok(file) = tokio::fs::File::open(path).await else {
        return;
    };
    let trace = format!("trace={trace}");
    let mut lines = tokio::io::BufReader::new(file).lines();
    while let Ok(Some(line)) = lines.next_line().await {
        if line.split_ascii_whitespace().any(|field| field == trace)
            && line
                .split_ascii_whitespace()
                .any(|field| field.starts_with("event=store_"))
        {
            println!("{line}");
        }
    }
}

async fn finish_fixture(client: &mut DevClientSession, phase: &str) -> TestResult {
    let trace = trace(client);
    let session = sqlx::types::Uuid::from_bytes(*client.join_snapshot().game_session_id.as_bytes());
    let (result, detail, _, _) = fixture_logout_retrying_busy_observed(
        client,
        Some(&mut |attempt, reply| {
            let reply = compact(reply);
            evidence(&format!(
                "G22_LOGOUT phase={phase} session={session} trace={trace} attempt={attempt} {reply}"
            ));
        }),
    )
    .await?;
    if result != Some(oteryn_protocol_oteryn::logout::LogoutResult::Accepted) {
        return Err(format!("step=logout phase={phase} trace={trace} observed={detail}").into());
    }
    Ok(())
}

const CAPABILITY: u32 = 154;

async fn browse(client: &mut DevClientSession, sort: u8, cursor: &str) -> TestResult<wire::Page> {
    let query = wire::Query {
        category: "featured".to_owned(),
        search: String::new(),
        sort,
        cursor: cursor.to_owned(),
    };
    let payload = query
        .encode()
        .map_err(|error| format!("step=browse observed=encode-{error:?}"))?;
    let (status, reply) = send(client, CAPABILITY, wire::COMMAND_TYPE, &payload).await?;
    if status != CommandStatus::Accepted {
        return Err(format!(
            "step=browse observed=status:{status:?} command={} sort={sort} continuation={}",
            wire::COMMAND_TYPE,
            !cursor.is_empty(),
        )
        .into());
    }
    let page = wire::Page::decode(&reply)
        .map_err(|error| format!("step=browse observed=decode-{error:?}"))?;
    Ok(page)
}

async fn journey(clients: &SeamClients<'_>, capture: Option<&Path>) -> TestResult {
    let expected = g22_store_browse::Expected::load()?;
    purchase_journey(clients, &expected).await?;
    g22_store_disconnect::run(clients, &expected, capture, true).await
}

async fn purchase_journey(
    clients: &SeamClients<'_>,
    expected: &g22_store_browse::Expected,
) -> TestResult {
    let mut client = connect_world(clients, 0x86).await?;
    let session = client.join_snapshot().game_session_id;
    let before = verdict::observe(g22_store_browse::purchase_and_check(
        &mut client,
        clients,
        expected,
    ))
    .await?;
    let trace = trace(&mut client);
    let (_, reply, attempt, _) =
        verdict::observe(harness_support::asserted_logout(&mut client, clients.url)).await?;
    let (quotes, ranked, sword) = before;
    evidence(&format!(
        "G22_LOGOUT phase=purchase trace={trace} attempt={attempt} reply={}",
        compact(&reply)
    ));
    drop(client);

    let mut fresh = connect_world(clients, 0x87).await?;
    let restored = verdict::observe(async {
        if fresh.join_snapshot().game_session_id == session {
            return Err("Store relog reused the original session".into());
        }
        let reloaded_quotes = g22_store_browse::catalogue(&mut fresh, expected, 0).await?;
        if reloaded_quotes != quotes {
            return Err("Store catalogue or Platform balance changed after relog".into());
        }
        evidence("G22_CHECK fresh-catalogue-balance PASS");
        let restored =
            g22_store_browse::ranked(&mut fresh, clients, expected, 0, true, false).await?;
        if restored != ranked {
            return Err("featured popularity order or catalogue changed after relog".into());
        }
        g22_store_browse::check_quotes(&reloaded_quotes, &restored.1, expected)?;
        g22_store_browse::check_sorts(&mut fresh, expected, 0, &restored.1, true).await?;
        g22_store_browse::check_sword_inbox(&mut fresh, clients, expected, &sword, true).await?;
        g22_store_browse::check_coin_history(&mut fresh, &sword).await?;
        Ok::<_, Box<dyn std::error::Error>>(())
    })
    .await;
    restored?;
    verdict::observe(finish_fixture(&mut fresh, "purchase-readback")).await?;
    evidence("G22_CHECK fresh-store-readback PASS");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compact_is_one_bounded_token() {
        assert_eq!(
            compact("step=a  observed=b\nneeded=c"),
            "step=a-observed=b-needed=c"
        );
        assert!(!compact(&"x ".repeat(500)).contains(' '));
        assert!(compact(&"y".repeat(900)).len() <= 400);
    }
}
