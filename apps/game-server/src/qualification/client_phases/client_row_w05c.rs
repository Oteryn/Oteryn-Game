//! W05c client replay capture: Rashid's weekday NPC dialogue and trade-window payloads.
use super::*;
use oteryn_dev_client::{DevClientSession, EntityRef};
use oteryn_protocol_oteryn::npc_service as service;

fn capture(root: &Path, name: &str, bytes: &[u8]) -> TestResult {
    use std::io::Write;

    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(root.join(name))?
        .write_all(bytes)?;
    Ok(())
}

async fn talk(
    client: &mut DevClientSession,
    npc: EntityRef,
    text: &str,
    domain: u32,
    capture_root: &Path,
    capture_name: &str,
) -> TestResult<(u64, Vec<u8>)> {
    tokio::time::sleep(Duration::from_millis(260)).await;
    let result = super::full_row_w05c::talk(client, npc, text).await?;
    let delta = client.session_mut().read_gated_delta(domain, 1).await?;
    if delta.server_sequence <= result {
        return Err(format!("W05c {text}: delta did not follow fresh result {result}").into());
    }
    capture(capture_root, capture_name, &delta.payload)?;
    capture(
        capture_root,
        &format!("{capture_name}.json"),
        &serde_json::to_vec(&(result, delta.server_sequence, delta.base_revision, delta.new_revision))?,
    )?;
    Ok((delta.server_sequence, delta.payload))
}

async fn journey(clients: &SeamClients<'_>) -> TestResult<String> {
    let capture_root = std::env::var_os("E2E_ALL_CAPTURE_DIR")
        .ok_or("W05c client capture: E2E_ALL_CAPTURE_DIR is missing")?;
    let capture_root = Path::new(&capture_root).join("w05c");
    std::fs::create_dir(&capture_root)?;
    let capture_root = capture_root.as_path();
    let bytes = std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?;
    let pin = serde_json::from_slice(&std::fs::read(required("NODE_BOOT_WORLD_PIN")?)?)?;
    let world = load_world(
        bytes,
        &pin,
        WorldId::decode(&clients.world)?,
        ChannelId::decode(&clients.channel)?,
    )?;
    let batch = std::env::var("OTERYN_E2E_ROW_BATCH")?;
    if batch != "all" && !batch.split_once(':').is_some_and(|(start, length)| {
        [start, length].into_iter().all(|value| {
            (1..=7).contains(&value.len()) && value.bytes().all(|byte| byte.is_ascii_digit())
        })
    }) {
        return Err("W05c client capture: batch spelling is unsupported by replay selector".into());
    }
    let target = super::full_row_w05c::weekday_tile(clients).await?;
    let dedicated = character_prep::dedicated_character(clients, "NODE_BOOT_W05C_CLIENT_ACCOUNT").await?;
    let clients = &dedicated.clients(clients);
    let mut client = super::full_row_w05c::admit_weekday(clients, world, target, 0x08).await?;
    let items = super::full_row_w05c::durable_items(clients).await?;
    let actor = super::full_row_w05c::approach(&mut client, world, target).await?;
    super::full_row_w05c::assert_unrecognized_refusal(clients, &mut client, actor).await?;
    super::full_row_w05c::logout(&mut client).await?;
    drop(client);
    super::full_row_w05c::grant_trader_precondition(clients).await?;

    let mut client = connect_character(clients, 0x0a, 0).await?;
    let actor = super::full_row_w05c::approach(&mut client, world, target).await?;
    let (conversation_sequence, conversation_bytes) = talk(
        &mut client,
        actor,
        "hi",
        service::STATE_DOMAIN_NPC_CONVERSATION,
        capture_root,
        "w05c-conversation.bin",
    )
    .await?;
    let conversation = service::decode_npc_conversation(&conversation_bytes)
        .map_err(|error| format!("conversation payload: {error:?}"))?;
    if conversation.open.map(|open| open.0) != Some(actor) || conversation.lines.is_empty() {
        return Err("W05c client capture: conversation not open for Rashid".into());
    }
    let (window_sequence, window_bytes) = talk(
        &mut client,
        actor,
        "trade",
        service::STATE_DOMAIN_NPC_TRADE_WINDOW,
        capture_root,
        "w05c-window.bin",
    )
    .await?;
    if conversation_sequence == 0 || window_sequence <= conversation_sequence {
        return Err("W05c client capture: invalid dialogue/window sequence".into());
    }
    let trade_details = client
        .session_mut()
        .is_selected(oteryn_protocol_oteryn::trade_details::CAPABILITY_TRADE_DETAILS_V1);
    let window = service::decode_npc_trade_window_for(&window_bytes, trade_details)
        .map_err(|error| format!("trade window payload: {error:?}"))?;
    if window.open.map(|open| open.0) != Some(actor) || window.offers.is_empty() {
        return Err("W05c client capture: Rashid trade window empty".into());
    }
    super::full_row_w05c::check_events(&mut client, Some(window_sequence))?;
    let first_session = client.join_snapshot().game_session_id;
    let saved = tile(client.world_spatial().actor_position)?;
    super::full_row_w05c::logout(&mut client).await?;
    drop(client);
    wait_character_released(clients, 0).await?;
    let mut fresh = connect_character(clients, 0x09, 0).await?;
    if fresh.join_snapshot().game_session_id == first_session
        || tile(fresh.world_spatial().actor_position)? != saved
        || !super::full_row_w05c::recognized_trader(clients).await?
        || super::full_row_w05c::durable_items(clients).await? != items
    {
        return Err("W05c client: relog changed position, trader recognition, or durable items".into());
    }
    let actor = super::full_row_w05c::approach(&mut fresh, world, target).await?;
    super::full_row_w05c::open_trade(&mut fresh, actor).await?;
    super::full_row_w05c::logout(&mut fresh).await?;
    wait_character_released(clients, 0).await?;
    if super::full_row_w05c::durable_items(clients).await? != items {
        return Err("W05c client: final logout changed durable items".into());
    }
    let expected = format!("trade_details={trade_details}\n");
    capture(capture_root, "w05c-expected.txt", expected.as_bytes())?;
    Ok(format!(
        "session={:?} conversation_sequence={conversation_sequence} window_sequence={window_sequence}",
        first_session,
    ))
}

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    match verdict::indexed_timeout(
        Duration::from_secs(1_800),
        verdict::observe(journey(clients)),
    )
    .await
    {
        Ok(Ok(expected)) => evidence(&format!(
            "e2e_capture scenario=W05c.client status=CAPTURED evidence={expected:?}"
        )),
        Ok(Err(error)) => evidence(&format!(
            "e2e_all scenario=W05c.client status=FAIL evidence={error}"
        )),
        Err(_) => evidence("e2e_all scenario=W05c.client status=FAIL evidence=timeout"),
    }
}
