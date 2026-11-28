//! W04 client replay capture: the real RAID_SCHEDULE_QUERY state reply and the refused malformed
//! query. The consumer is `apply` in `apps/client/src/features/0149-raid-schedule/protocol.rs`.
use super::*;
use oteryn_dev_client::client_runtime::raid_schedule as wire;

use sha2::{Digest, Sha256};
use std::fmt::Write as _;
use std::io::Write as _;

async fn journey(clients: &SeamClients<'_>) -> TestResult<String> {
    let mut client = connect_world(clients, 0xfd).await?;
    if !client
        .selected_capabilities()
        .contains(&wire::CAPABILITY_RAID_SCHEDULE_V1)
    {
        return Err("admission did not offer raid-schedule capability 149".into());
    }
    let (_, initial) = query(&mut client).await?;
    assert_unannounced(&mut client)?;
    if !initial.raid_key.is_empty()
        || initial.running
        || initial.committed_steps != 0
        || initial.active_creatures != 0
    {
        return Err(format!("expected idle schedule before Badger wave: {:?}", initial).into());
    }
    let mut wave = None;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(90);
    verdict::Harness::global().bounded_wait(deadline, "observe-badger");
    let (wave, reply) = loop {
        let (reply, state) = query(&mut client).await?;
        assert_unannounced(&mut client)?;
        if state.raid_key == "raid:badger"
            && state.running
            && state.committed_steps == 1
            && state.active_creatures == 100
        {
            wave = Some(reply);
        } else if assert_completed_badger(&state).is_ok()
            && let Some(wave) = wave.take()
        {
            break (wave, reply);
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(format!(
                "expected running Badger wave and exact completed state: saw_wave={} observed={state:?}", wave.is_some()
            ).into());
        }
        client.service_liveness(Duration::from_secs(1)).await?;
    };
    let refused = client
        .session_mut()
        .gated_command(
            wire::CAPABILITY_RAID_SCHEDULE_V1,
            wire::COMMAND_TYPE_RAID_SCHEDULE_QUERY,
            &[0],
        )
        .await?;
    if refused.status != CommandStatus::Rejected || !refused.payload.is_empty() {
        return Err(format!("malformed query was not refused: {refused:?}").into());
    }
    let after_refusal = client
        .session_mut()
        .gated_command(
            wire::CAPABILITY_RAID_SCHEDULE_V1,
            wire::COMMAND_TYPE_RAID_SCHEDULE_QUERY,
            &[],
        )
        .await?;
    if after_refusal.status != CommandStatus::Accepted || after_refusal.payload != reply.payload {
        return Err("raid schedule changed across the malformed refusal".into());
    }
    assert_unannounced(&mut client)?;
    let session = uuid_text(client.join_snapshot().game_session_id.as_bytes());
    if client.session_mut().logout().await?.result
        != Some(oteryn_protocol_oteryn::logout::LogoutResult::Accepted)
    {
        return Err("Badger observation logout refused".into());
    }
    drop(client);
    let mut fresh = connect_world(clients, 0xfc).await?;
    let fresh_session = uuid_text(fresh.join_snapshot().game_session_id.as_bytes());
    if session == fresh_session {
        return Err("Badger relog reused the observation session".into());
    }
    let (restored, state) = query(&mut fresh).await?;
    assert_completed_badger(&state)?;
    assert_unannounced(&mut fresh)?;
    let root = std::env::var_os("E2E_ALL_CAPTURE_DIR").ok_or("missing live capture directory")?;
    let bytes = serde_json::to_vec(&serde_json::json!({
        "session": session,
        "wave": (wave.command_id, wave.server_sequence, wave.status as u32, &wave.payload),
        "accepted": (reply.command_id, reply.server_sequence, reply.status as u32, &reply.payload),
        "refused": (refused.command_id, refused.server_sequence, refused.status as u32, &refused.payload),
        "fresh_session": fresh_session,
        "restored": (restored.command_id, restored.server_sequence, restored.status as u32, &restored.payload),
    }))?;
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(Path::new(&root).join("w04-exchange.json"))?
        .write_all(&bytes)?;
    let mut digest = String::with_capacity(64);
    for byte in Sha256::digest(&bytes) {
        write!(digest, "{byte:02x}")?;
    }
    Ok(digest)
}

async fn query(
    client: &mut oteryn_dev_client::DevClientSession,
) -> TestResult<(
    oteryn_dev_client::client_runtime::server_mechanic::ServerMechanicResponse,
    wire::RaidScheduleState,
)> {
    let reply = client
        .session_mut()
        .gated_command(
            wire::CAPABILITY_RAID_SCHEDULE_V1,
            wire::COMMAND_TYPE_RAID_SCHEDULE_QUERY,
            &[],
        )
        .await?;
    if reply.status != CommandStatus::Accepted {
        return Err(format!("RAID_SCHEDULE_QUERY status={:?}", reply.status).into());
    }
    let state = wire::decode_raid_schedule_state(&reply.payload)
        .map_err(|error| format!("raid state malformed: {error:?}"))?;
    Ok((reply, state))
}

fn assert_completed_badger(state: &wire::RaidScheduleState) -> TestResult {
    // The admitted Badger variant has one wave of 100 and one completion step.
    if state.raid_key != "raid:badger"
        || state.running
        || state.committed_steps != 2
        || state.active_creatures != 100
    {
        return Err(format!(
            "expected completed Badger wave with 100 retained creatures: {state:?}"
        )
        .into());
    }
    Ok(())
}

fn assert_unannounced(client: &mut oteryn_dev_client::DevClientSession) -> TestResult {
    use oteryn_protocol_oteryn::zones_nologout::ServerMessage;
    for event in client.take_events() {
        if let oteryn_dev_client::SessionEvent::ServerMessage(delta) = event
            && matches!(
                delta.value,
                ServerMessage::Warning(_) | ServerMessage::Advance(_)
            )
        {
            return Err(format!(
                "unexpected announcement during unannounced Badger raid: {:?}",
                delta.value
            )
            .into());
        }
    }
    Ok(())
}

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    match verdict::indexed_timeout(Duration::from_secs(120), verdict::observe(journey(clients)))
        .await
    {
        Ok(Ok(observed)) => evidence(&format!(
            "e2e_all scenario=W04.client status=CAPTURED evidence={observed}"
        )),
        Ok(Err(error)) => evidence(&format!(
            "e2e_all scenario=W04.client status=FAIL evidence={error}"
        )),
        Err(_) => evidence("e2e_all scenario=W04.client status=FAIL evidence=timeout"),
    }
}
