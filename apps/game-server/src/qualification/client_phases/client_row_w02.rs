//! W02 client replay capture: the real BOSS_COOLDOWNS reply and the BOSS_LEVER reply for the
//! Faceless Bane lever sent from the admission position, requiring the typed Position refusal.
//! The consumer is `apply_result` in `crates/client-ui/src/features/0117-boss-encounter/protocol.rs`.
use super::*;
use oteryn_dev_client::client_runtime::boss_encounter as wire;

const BOSS: &str = "oteryn:boss.faceless_bane";

const CAPABILITIES: &[u32] = &[
    oteryn_protocol_oteryn::item_view::CAPABILITY_ITEM_VIEW_MOVE_V1,
    oteryn_protocol_oteryn::world_interaction::CAPABILITY_WORLD_INTERACTION_V1,
    oteryn_protocol_oteryn::world_map::CAPABILITY_WORLD_MAP_VIEW_V1,
    oteryn_protocol_oteryn::logout::CAPABILITY_LOGOUT_V1,
    oteryn_protocol_oteryn::capability_tables::CAPABILITY_WORLD_SPATIAL_FIELDS,
    wire::CAPABILITY_BOSS_ENCOUNTER_V1,
];

fn take_wire(wire: &client_row_m04::ObservedWire) -> TestResult<Vec<u8>> {
    let mut captured = wire.lock().map_err(|_| "W02 capture lock poisoned")?;
    if captured.is_empty() {
        return Err("W02 capture phase produced no frames".into());
    }
    Ok(std::mem::take(&mut *captured))
}

async fn journey(clients: &SeamClients<'_>) -> TestResult<String> {
    use sha2::{Digest, Sha256};

    let root = std::env::var_os("E2E_ALL_CAPTURE_DIR").ok_or("W02 capture directory required")?;
    let path = Path::new(&root).join("w02-exchange.json");
    if path.try_exists()? {
        return Err("W02 capture already exists".into());
    }

    let wire = client_row_m04::ObservedWire::default();
    let mut client = client_row_i12::connect_for_capture(clients, 0x01, 1, CAPABILITIES, |tls| {
        client_row_m04::PushWire {
            tls,
            received: wire.clone(),
        }
    })
    .await?;
    let initial = take_wire(&wire)?;
    let session = client.join_snapshot().game_session_id;
    let position = client.world_spatial().actor_position;
    let inventory = client.inventory().ok_or("W02 inventory missing")?.clone();
    let query = wire::query_taints("").ok_or("cooldown encoder")?;
    let cooldowns = client
        .gated_command(query.capability, query.kind, &query.payload)
        .await?;
    let snapshot = wire::decode(&cooldowns.payload)
        .ok_or_else(|| format!("malformed cooldown response: {cooldowns:?}"))?;
    if cooldowns.status != CommandStatus::Accepted
        || !snapshot.cooldowns.is_empty()
        || !snapshot.progress.is_empty()
        || snapshot.points != 0
        || snapshot.cooldown_next.is_some()
        || snapshot.progress_next.is_some()
    {
        return Err(format!("unexpected fresh boss state: {cooldowns:?}").into());
    }

    let query_frames = take_wire(&wire)?;
    let lever_request =
        wire::encode_boss_key(BOSS).map_err(|error| format!("boss key: {error:?}"))?;
    let lever = client
        .gated_command(
            wire::CAPABILITY_BOSS_ENCOUNTER_V1,
            wire::COMMAND_TYPE_BOSS_LEVER,
            &lever_request,
        )
        .await?;
    let reply = wire::decode_boss_activity_reply(&lever.payload)
        .map_err(|error| format!("lever reply malformed: {error:?} response={lever:?}"))?;
    if lever.status == CommandStatus::Rejected {
        evidence(&format!(
            "W02_REFUSAL session={session:?} command_id={} server_sequence={} reply={reply:?}",
            lever.command_id, lever.server_sequence
        ));
    }
    if lever.status != CommandStatus::Rejected
        || reply != wire::BossActivityReply::Refused(wire::BossActivityRefusal::Position)
        || client.join_snapshot().game_session_id != session
        || client.world_spatial().actor_position != position
        || client.inventory() != Some(&inventory)
        || cooldowns.command_id.checked_add(1) != Some(lever.command_id)
        || cooldowns.server_sequence >= lever.server_sequence
        || !client.take_duplicate_outcomes().is_empty()
    {
        return Err(
            format!("expected typed Position refusal with unchanged state: {lever:?}").into(),
        );
    }

    let lever_frames = take_wire(&wire)?;
    harness_support::asserted_session_logout(&mut client, clients.url).await?;
    full_row_w02::assert_no_collateral(client.take_events())?;
    let logout_frames = take_wire(&wire)?;

    let bytes = serde_json::to_vec(&serde_json::json!({
        "session": uuid_text(session.as_bytes()),
        "character": clients.characters[1],
        "capabilities": CAPABILITIES,
        "initial": initial,
        "query_frames": query_frames,
        "lever_frames": lever_frames,
        "logout_frames": logout_frames,
        "query": [query.capability, query.kind],
        "query_payload": query.payload,
        "cooldowns": [cooldowns.command_id, cooldowns.server_sequence],
        "lever": [lever.command_id, lever.server_sequence],
        "lever_request": lever_request,
    }))?;
    let mut capture = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)?;
    std::io::Write::write_all(&mut capture, &bytes)?;
    let digest: String = Sha256::digest(&bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    Ok(format!(
        "session={} sha256={digest}",
        uuid_text(session.as_bytes())
    ))
}

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    match verdict::indexed_timeout(Duration::from_secs(120), verdict::observe(journey(clients)))
        .await
    {
        Ok(Ok(observed)) => evidence(&format!(
            "e2e_all scenario=W02.client status=CAPTURED evidence={observed}"
        )),
        Ok(Err(error)) => evidence(&format!(
            "e2e_all scenario=W02.client status=FAIL evidence={error}"
        )),
        Err(_) => evidence("e2e_all scenario=W02.client status=FAIL evidence=timeout"),
    }
}
