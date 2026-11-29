//! G22 Store browse, Platform balance and popularity readback (command 6118).
//! A disposable Platform wallet funds one real purchase, followed by a fresh-session readback.

use super::*;
use harness_support::{RetryAttempt, retry_busy_bounded};
use oteryn_dev_client::{DevClientSession, native_session::GatedCommandResult};
use oteryn_protocol_oteryn::CommandStatus;
use oteryn_protocol_oteryn::store::browse as wire;

#[path = "g22_store_browse.rs"]
mod g22_store_browse;

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    let started = std::time::Instant::now();
    let result =
        verdict::indexed_timeout(Duration::from_secs(90), verdict::observe(journey(clients))).await;
    let (status, detail) = match result {
        Ok(Ok(())) => ("PASS", "store-browse-and-popularity-validated".to_owned()),
        Ok(Err(error)) => ("FAIL", compact(&error.to_string())),
        Err(_) => ("FAIL", "step=journey-observed=timeout".to_owned()),
    };
    evidence(&format!(
        "e2e_all scenario=G22.full status={status} seconds={:.3} evidence={detail}",
        started.elapsed().as_secs_f64()
    ));
}

fn compact(value: &str) -> String {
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
    gate(client, capability)?;
    let busy = |reply: &GatedCommandResult| {
        reply.status == CommandStatus::Rejected
            && reply.payload == oteryn_protocol_oteryn::COMMAND_BUSY_REFUSAL
    };
    let mut retrying = false;
    let result = retry_busy_bounded(
        4,
        |(reply, _)| busy(reply),
        async || {
            if retrying {
                client.service_liveness(Duration::from_millis(50)).await?;
            }
            let (reply, frame) = client
                .session_mut()
                .gated_command_with_frame(capability, command, payload)
                .await?;
            // Browse returns this Busy before reconciliation and any writes.
            let state_unchanged = command == wire::COMMAND_TYPE && busy(&reply);
            retrying = state_unchanged;
            Ok(RetryAttempt {
                reply: (reply, frame),
                state_unchanged,
                server_ts: None,
            })
        },
        |attempt, observation| {
            let (reply, frame) = &observation.reply;
            if reply.status == CommandStatus::Rejected {
                use std::fmt::Write;
                let mut hex = String::new();
                for byte in frame {
                    let _ = write!(hex, "{byte:02x}");
                }
                let kind = if busy(reply) { "G22_BUSY" } else { "G22_REFUSAL" };
                evidence(&format!(
                    "{kind} command={command} attempt={attempt} command_id={} server_sequence={} status={:?} payload={:02x?} frame={hex}",
                    reply.command_id, reply.server_sequence, reply.status, reply.payload
                ));
            }
        },
    )
    .await?;
    let (reply, _) = result;
    if !busy(&reply) {
        client.service_liveness(Duration::from_millis(50)).await?;
    }
    Ok((reply.status, reply.payload))
}

async fn finish(client: &mut DevClientSession) -> TestResult {
    if client.session_mut().logout().await?.result
        != Some(oteryn_protocol_oteryn::logout::LogoutResult::Accepted)
    {
        return Err("step=logout observed=refused".into());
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

async fn journey(clients: &SeamClients<'_>) -> TestResult {
    let mut client = connect_world(clients, 0x86).await?;
    let session = client.join_snapshot().game_session_id;
    let expected = g22_store_browse::Expected::load()?;
    let before = verdict::observe(g22_store_browse::purchase_and_check(
        &mut client,
        clients,
        &expected,
    ))
    .await;
    let closed = verdict::observe(finish(&mut client)).await;
    let (quotes, ranked) = before?;
    closed?;
    drop(client);

    let mut fresh = connect_world(clients, 0x87).await?;
    let restored = verdict::observe(async {
        if fresh.join_snapshot().game_session_id == session {
            return Err("Store relog reused the original session".into());
        }
        let reloaded_quotes = g22_store_browse::catalogue(&mut fresh, &expected, 0).await?;
        if reloaded_quotes != quotes {
            return Err("Store catalogue or Platform balance changed after relog".into());
        }
        evidence("G22_CHECK fresh-catalogue-balance PASS");
        let restored = g22_store_browse::ranked(&mut fresh, clients, &expected, 0, true).await?;
        if restored != ranked {
            return Err("featured popularity order or catalogue changed after relog".into());
        }
        g22_store_browse::check_quotes(&reloaded_quotes, &restored.1, &expected)?;
        Ok::<_, Box<dyn std::error::Error>>(())
    })
    .await;
    let closed = verdict::observe(finish(&mut fresh)).await;
    restored?;
    closed?;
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
