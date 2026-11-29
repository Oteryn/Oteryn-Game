//! W11 capture of the live taint projection and typed starter lever refusal.
use super::full_row_w11::{STARTER_TAINTS, command, durable_starter_state, logout};
use super::*;
use oteryn_dev_client::client_runtime::boss_encounter as wire;
use sha2::{Digest, Sha256};

const BOSS: &str = "oteryn:creature.goshnar_s_cruelty";

fn capture(root: &Path, name: &str, bytes: &[u8]) -> TestResult {
    use std::io::Write as _;

    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(root.join(name))?
        .write_all(bytes)?;
    Ok(())
}

async fn read_taints(client: &mut oteryn_dev_client::DevClientSession) -> TestResult<wire::Taints> {
    let query = wire::query_taints("").ok_or("taint query encoder")?;
    let reply = command(client, query.kind, &query.payload).await?;
    if reply.status != CommandStatus::Accepted {
        return Err(format!("taint readback status={:?}", reply.status).into());
    }
    wire::decode(&reply.payload)
        .and_then(|snapshot| snapshot.taints)
        .ok_or_else(|| "taint readback missing".into())
}

async fn journey(clients: &SeamClients<'_>) -> TestResult<String> {
    let root = std::env::var_os("E2E_ALL_CAPTURE_DIR").ok_or("W11 capture directory missing")?;
    let root = Path::new(&root);
    let mut client = connect_world(clients, 0x02).await?;
    let query = wire::query_taints("").ok_or("taint query encoder")?;
    let durable_before = durable_starter_state(&clients.characters[1]).await?;
    let taints = command(&mut client, query.kind, &query.payload).await?;
    if taints.status != CommandStatus::Accepted {
        return Err(format!("taint query status={:?}", taints.status).into());
    }
    let snapshot = wire::decode(&taints.payload).ok_or("malformed taint snapshot")?;
    let taint = snapshot.taints.ok_or("taint projection absent")?;
    if taint != STARTER_TAINTS {
        return Err(format!("unexpected starter taints: {taint:?}").into());
    }
    let inventory_before = client.inventory().cloned();
    let container_before = client.open_container().cloned();
    let nested_before = client.session_mut().container_views().cloned();
    let lever = command(
        &mut client,
        wire::COMMAND_TYPE_BOSS_LEVER,
        &wire::encode_boss_key(BOSS).map_err(|error| format!("boss key: {error:?}"))?,
    )
    .await?;
    let reply = wire::decode_boss_activity_reply(&lever.payload)
        .map_err(|error| format!("lever reply malformed: {error:?} status={:?}", lever.status))?;
    if lever.status != CommandStatus::Rejected
        || reply != wire::BossActivityReply::Refused(wire::BossActivityRefusal::Level)
    {
        return Err(format!("starter lever status={:?} reply={reply:?}", lever.status).into());
    }
    if read_taints(&mut client).await? != taint
        || client.inventory() != inventory_before.as_ref()
        || client.open_container() != container_before.as_ref()
        || client.session_mut().container_views() != nested_before.as_ref()
    {
        return Err("typed lever refusal changed starter state".into());
    }
    let original = client.join_snapshot().game_session_id;
    logout(&mut client).await?;
    if client.inventory() != inventory_before.as_ref()
        || client.open_container() != container_before.as_ref()
        || client.session_mut().container_views() != nested_before.as_ref()
    {
        return Err("late inventory or container change through logout".into());
    }
    drop(client);
    let mut fresh = connect_world(clients, 0xb5).await?;
    if fresh.join_snapshot().game_session_id == original || read_taints(&mut fresh).await? != taint
    {
        return Err("W11 refusal taints did not survive fresh admission".into());
    }
    if durable_starter_state(&clients.characters[1]).await? != durable_before {
        return Err("starter quest or inventory rows changed after refused entry".into());
    }
    logout(&mut fresh).await?;

    let session = uuid_text(original.as_bytes());
    let frames = [taints, lever].map(|frame| {
        (
            frame.command_id,
            frame.server_sequence,
            format!("{:?}", frame.status),
            frame.payload,
        )
    });
    let bytes = serde_json::to_vec(&(&session, frames))?;
    let digest: String = Sha256::digest(&bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    capture(root, "w11-live.json", &bytes)?;
    Ok(format!("session={session} sha256={digest}"))
}

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    match verdict::indexed_timeout(Duration::from_secs(120), verdict::observe(journey(clients)))
        .await
    {
        Ok(Ok(observed)) => evidence(&format!(
            "e2e_capture scenario=W11.client status=CAPTURED evidence={observed}"
        )),
        Ok(Err(error)) => evidence(&format!(
            "e2e_all scenario=W11.client status=FAIL evidence={error}"
        )),
        Err(_) => evidence("e2e_all scenario=W11.client status=FAIL evidence=timeout"),
    }
}
