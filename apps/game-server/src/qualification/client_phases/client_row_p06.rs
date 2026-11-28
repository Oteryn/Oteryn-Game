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
    expected_mana: Option<u32>,
) -> TestResult<(WheelResponse, wheel::WheelAllocationReply)> {
    let command = WheelCommand::new(wheel::COMMAND_TYPE_WHEEL_ALLOCATION, payload)
        .ok_or("Wheel runtime rejected the command")?;
    let response = if let Some(expected_mana) = expected_mana {
        client.take_events();
        let result = client
            .session_mut()
            .gated_command(wheel::CAPABILITY_WHEEL_ALLOCATION_V1, command.kind, &command.payload)
            .await?;
        if result.status != CommandStatus::Accepted {
            return Err(format!("{name} status={:?}", result.status).into());
        }
        let receipt = wheel::decode_wheel_reply(&result.payload)
            .map_err(|error| format!("{name} receipt: {error:?}"))?;
        if receipt.refused {
            return Err(format!("{name} current-revision save refused: {receipt:?}").into());
        }
        let vitals = full_row_p06::next_vitals(client, name, result.server_sequence).await?;
        if vitals.max_mana != expected_mana {
            return Err(format!("{name} maximum mana expected {expected_mana}, observed {}", vitals.max_mana).into());
        }
        let query = WheelCommand::new(wheel::COMMAND_TYPE_WHEEL_ALLOCATION, vec![8, 0])
            .ok_or("Wheel runtime rejected the readback command")?;
        let current = wheel_allocation::send(client.session_mut(), &query).await?;
        if current.status != CommandStatus::Accepted {
            return Err(format!("{name} readback status={:?}", current.status).into());
        }
        WheelResponse { payload: result.payload, ..current }
    } else {
        wheel_allocation::send(client.session_mut(), &command).await?
    };
    if response.status != CommandStatus::Accepted {
        return Err(format!("{name} status={:?}", response.status).into());
    }
    let resources = response.resources.as_deref().ok_or("Atelier resources absent")?;
    oteryn_protocol_oteryn::atelier::resources::decode_reply(resources)
        .map_err(|error| format!("{name} Atelier resources: {error:?}"))?;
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
    let (query, initial) = send(&mut client, vec![8, 0], "query", &roots, None).await?;
    let query_receipt = wheel::decode_wheel_reply(&query.payload)
        .map_err(|error| format!("query receipt: {error:?}"))?;
    if initial.refused || query_receipt != initial || query.atelier.is_none()
        || initial.revision != revision || initial.points != [0; 36]
    {
        return Err(format!("unexpected clean baseline at revision {revision}: {initial:?}").into());
    }
    let baseline_mana = client.actor_vitals().ok_or("baseline vitals absent")?.max_mana;
    let save = |byte, count, expected_revision| {
        let mut points = [0; 36];
        points[CORE_SLOT] = count;
        let mut occurrence = [byte; 16];
        occurrence[6] = 0x70;
        occurrence[8] = 0x80;
        wheel::encode_wheel_request(&wheel::WheelAllocationRequest {
            action: 1,
            occurrence,
            expected_revision,
            points,
            vessels: (!atelier_v2).then_some([None; 4]),
        }).map_err(|error| format!("save encoder: {error:?}"))
    };
    let mut committed = initial;
    let mut committed_response = query;
    for (name, byte, count) in [("first", 0x26, 25), ("fifty", 0x27, 50), ("committed", 0x28, 25)] {
        let payload = save(byte, count, committed.revision)?;
        capture(&roots, &format!("p06-{name}-request.bin"), &payload)?;
        let mana = baseline_mana + 6 * u32::from(count);
        let (response, current) = send(&mut client, payload, name, &roots, Some(mana)).await?;
        let receipt = wheel::decode_wheel_reply(&response.payload)
            .map_err(|error| format!("{name} receipt: {error:?}"))?;
        let mut points = [0; 36];
        points[CORE_SLOT] = count;
        if current.refused || receipt != current || current.revision != committed.revision + 1
            || current.points != points || response.atelier.is_none()
        {
            return Err(format!("{name} did not commit: {receipt:?} {current:?}").into());
        }
        evidence(&format!(
            "P06_CLIENT_SAVE step={name} revision={} points={count} max_mana={mana}",
            current.revision
        ));
        committed = current;
        committed_response = response;
        tokio::time::sleep(Duration::from_millis(490)).await;
    }
    let payload = save(0x29, 50, revision + 1)?;
    capture(&roots, "p06-stale-request.bin", &payload)?;
    let (stale, after) = send(&mut client, payload, "stale", &roots, None).await?;
    let receipt = wheel::decode_wheel_reply(&stale.payload)
        .map_err(|error| format!("stale receipt: {error:?}"))?;
    if !receipt.refused || receipt.points != committed.points || receipt.revision != committed.revision
        || after != committed || stale.atelier != committed_response.atelier || stale.resources != committed_response.resources
    {
        return Err(format!("older save was not refused unchanged: {receipt:?} {after:?}").into());
    }
    let stale_mana = client.actor_vitals().ok_or("post-refusal vitals absent")?.max_mana;
    if stale_mana != baseline_mana + 150 {
        return Err(format!("stale Save changed maximum mana to {stale_mana}").into());
    }
    evidence(&format!(
        "P06_CLIENT_STALE requested_revision={} current_revision={} unchanged_points=25 max_mana={stale_mana}",
        revision + 1,
        committed.revision
    ));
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
    let (relogged, durable) = send(&mut client, vec![8, 0], "relog", &roots, None).await?;
    let relog_receipt = wheel::decode_wheel_reply(&relogged.payload)
        .map_err(|error| format!("relog receipt: {error:?}"))?;
    if durable != committed || relog_receipt != committed {
        return Err(format!("relog lost committed Wheel state: {durable:?}").into());
    }
    let logout = client.session_mut().logout().await?;
    if logout.result != Some(oteryn_protocol_oteryn::logout::LogoutResult::Accepted) {
        return Err(format!("Wheel verification logout observed {logout:?}").into());
    }
    evidence(&format!(
        "P06_CLIENT_RELOG fresh_session=true revision={} points=25",
        durable.revision
    ));
    let expected = format!(
        "atelier_v2={atelier_v2}\nrevision={revision}\nallocated=0\ncore_slot=0\nstale_refused=true\nstale_current_revision={}\n",
        committed.revision
    );
    capture(&roots, "p06-expected.txt", expected.as_bytes())?;
    Ok(expected.replace('\n', ";"))
}

pub(super) async fn run_packet(clients: &SeamClients<'_>, full_reset: Option<bool>) {
    match verdict::observe(run_capture(clients, full_reset)).await {
        Ok(expected) => evidence(&format!(
            "e2e_capture scenario=P06.client status=CAPTURED evidence={expected}"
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
