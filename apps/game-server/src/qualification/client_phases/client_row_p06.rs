//! P06 client replay capture: real WHEEL_ALLOCATION replies for the current-state query and a
//! stale-revision Save, each with the current Wheel/Atelier/resource frames that
//! `wheel_allocation::send` collects. The consumer is `apply_result` in
//! `crates/client-ui/src/features/0148-wheel-allocation/protocol.rs`.
use super::*;
use oteryn_dev_client::DevClientSession;
use oteryn_dev_client::client_runtime::wheel_allocation::{self, WheelCommand, WheelResponse};
use oteryn_protocol_oteryn::wheel;
use std::{io::Write, path::PathBuf};

const CORE_SLOT: usize = 20;

fn capture(roots: &[PathBuf], name: &str, bytes: &[u8]) -> TestResult {
    for root in roots {
        std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(root.join(name))?
            .write_all(bytes)?;
    }
    Ok(())
}

async fn send(
    client: &mut DevClientSession,
    payload: Vec<u8>,
    name: &str,
    roots: &[PathBuf],
) -> TestResult<(WheelResponse, wheel::WheelAllocationReply)> {
    let command = WheelCommand::new(wheel::COMMAND_TYPE_WHEEL_ALLOCATION, payload)
        .ok_or("Wheel runtime rejected the command")?;
    let response = wheel_allocation::send(client.session_mut(), &command).await?;
    if response.status != CommandStatus::Accepted {
        return Err(format!("{name} status={:?}", response.status).into());
    }
    capture(roots, &format!("p06-{name}-receipt.bin"), &response.payload)?;
    for (suffix, frame) in [
        ("wheel", &response.wheel),
        ("atelier", &response.atelier),
        ("resources", &response.resources),
    ] {
        if let Some(bytes) = frame {
            capture(roots, &format!("p06-{name}-{suffix}.bin"), bytes)?;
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

async fn journey(clients: &SeamClients<'_>, mut client: DevClientSession, revision: u64) -> TestResult<String> {
    let roots: Vec<_> = ["E2E_ALL_CAPTURE_DIR", "NODE_BOOT_P06_CAPTURE_DIR"]
        .into_iter()
        .filter_map(std::env::var_os)
        .map(PathBuf::from)
        .collect();
    if roots.is_empty() {
        return Err("Wheel replay capture directory absent".into());
    }
    let atelier_v2 = client.selected_capabilities().contains(
        &oteryn_protocol_oteryn::atelier::v2::CAPABILITY_GEM_ATELIER_V2,
    );
    if !client
        .selected_capabilities()
        .contains(&wheel::CAPABILITY_WHEEL_ALLOCATION_V1)
    {
        return Err("admission omitted Wheel capability 148".into());
    }
    let (query, initial) = send(&mut client, vec![8, 0], "query", &roots).await?;
    let query_receipt = wheel::decode_wheel_reply(&query.payload)
        .map_err(|error| format!("query receipt: {error:?}"))?;
    if initial.refused || query_receipt != initial || query.atelier.is_none()
        || initial.revision != revision || initial.points != [0; 36]
    {
        return Err(format!("unexpected clean baseline at revision {revision}: {initial:?}").into());
    }
    let save = |byte, count| {
        let mut points = [0; 36];
        points[CORE_SLOT] = count;
        let mut occurrence = [byte; 16];
        occurrence[6] = 0x70;
        occurrence[8] = 0x80;
        wheel::encode_wheel_request(&wheel::WheelAllocationRequest {
            action: 1,
            occurrence,
            expected_revision: revision,
            points,
            vessels: (!atelier_v2).then_some([None; 4]),
        }).map_err(|error| format!("save encoder: {error:?}"))
    };
    let (accepted, committed) = send(&mut client, save(0x28, 25)?, "committed", &roots).await?;
    let mut points = [0; 36];
    points[CORE_SLOT] = 25;
    let accepted_receipt = wheel::decode_wheel_reply(&accepted.payload)
        .map_err(|error| format!("current save receipt: {error:?}"))?;
    if committed.refused || accepted_receipt.refused || committed.revision != revision + 1
        || committed.points != points || accepted_receipt.points != points
        || accepted_receipt.revision != committed.revision || accepted.atelier.is_none()
    {
        return Err(format!("current-revision save did not commit: {accepted_receipt:?} {committed:?}").into());
    }
    tokio::time::sleep(Duration::from_millis(490)).await;
    let payload = save(0x29, 50)?;
    capture(&roots, "p06-stale-request.bin", &payload)?;
    let (stale, after) = send(&mut client, payload, "stale", &roots).await?;
    let receipt = wheel::decode_wheel_reply(&stale.payload)
        .map_err(|error| format!("stale receipt: {error:?}"))?;
    if !receipt.refused || receipt.points != points || receipt.revision != revision + 1
        || after != committed || stale.atelier != accepted.atelier || stale.resources != accepted.resources
    {
        return Err(format!("older save was not refused unchanged: {receipt:?} {after:?}").into());
    }
    let previous = client.join_snapshot().game_session_id;
    let logout = client.session_mut().logout().await?;
    if logout.result != Some(oteryn_protocol_oteryn::logout::LogoutResult::Accepted) {
        return Err(format!("Wheel capture logout observed {logout:?}").into());
    }
    drop(client);
    wait_character_released(clients, 0).await?;
    let mut client = connect_character(clients, 0x2a, 0).await?;
    if client.join_snapshot().game_session_id == previous {
        return Err("Wheel verification reused the original session".into());
    }
    let (relogged, durable) = send(&mut client, vec![8, 0], "relog", &roots).await?;
    let relog_receipt = wheel::decode_wheel_reply(&relogged.payload)
        .map_err(|error| format!("relog receipt: {error:?}"))?;
    if durable != committed || relog_receipt != committed {
        return Err(format!("relog lost committed Wheel state: {durable:?}").into());
    }
    let logout = client.session_mut().logout().await?;
    if logout.result != Some(oteryn_protocol_oteryn::logout::LogoutResult::Accepted) {
        return Err(format!("Wheel verification logout observed {logout:?}").into());
    }
    let expected = format!(
        "atelier_v2={atelier_v2}\nrevision={revision}\nallocated=0\ncore_slot=0\nstale_refused=true\nstale_current_revision={}\n",
        revision + 1
    );
    capture(&roots, "p06-expected.txt", expected.as_bytes())?;
    Ok(expected.replace('\n', ";"))
}

pub(super) async fn run_packet(clients: &SeamClients<'_>, full_reset: Option<bool>) {
    match verdict::observe(run_capture(clients, full_reset)).await {
        Ok(expected) => evidence(&format!(
            "e2e_all scenario=P06.client status=CAPTURED evidence={expected}"
        )),
        Err(error) => evidence(&format!(
            "e2e_all scenario=P06.client status=FAIL evidence={error}"
        )),
    }
}

async fn run_capture(clients: &SeamClients<'_>, full_reset: Option<bool>) -> TestResult<String> {
    let dedicated = character_prep::dedicated_character(clients, "NODE_BOOT_Q_P06_ACCOUNT").await?;
    let scope = dedicated.clients(clients);
    let revision = baseline_revision(full_reset)?;
    let setup = async {
        if full_reset.is_some() {
            full_row_p06::connect_eligible(&scope, 0x28).await
        } else {
            full_row_p06::prepare_promotion(&scope, true).await
        }
    };
    let result = async {
        let client = verdict::indexed_timeout(Duration::from_secs(360), setup)
            .await.map_err(|_| "Wheel capture preparation timed out")??;
        verdict::indexed_timeout(Duration::from_secs(120), journey(&scope, client, revision))
            .await.map_err(|_| "Wheel capture journey timed out")?
    }.await;
    let cleanup = release_row_characters(&scope).await;
    result.and_then(|expected| cleanup.map(|()| expected))
}

fn baseline_revision(full_reset: Option<bool>) -> TestResult<u64> {
    match full_reset {
        None => Ok(0),
        Some(true) => Ok(4),
        Some(false) => Err("aggregate P06.full did not verify its durable reset".into()),
    }
}

#[test]
fn p06_baseline_requires_verified_aggregate_reset() -> TestResult {
    assert_eq!(baseline_revision(None)?, 0);
    assert_eq!(baseline_revision(Some(true))?, 4);
    assert!(baseline_revision(Some(false)).is_err());
    Ok(())
}
