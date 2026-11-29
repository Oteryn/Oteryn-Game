//! W05c client replay capture: Rashid's weekday NPC dialogue and trade-window payloads.
use super::*;
use oteryn_dev_client::{DevClientSession, EntityRef};
use oteryn_protocol_oteryn::npc_service as service;
use sha2::{Digest, Sha256};

fn capture(root: &Path, name: &str, bytes: &[u8]) -> TestResult {
    use std::io::Write;

    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(root.join(name))?
        .write_all(bytes)?;
    Ok(())
}

pub(super) async fn talk(
    client: &mut DevClientSession,
    npc: EntityRef,
    text: &str,
    domain: u32,
    capture_root: &Path,
    capture_name: &str,
) -> TestResult<(u64, Vec<u8>)> {
    tokio::time::sleep(Duration::from_millis(260)).await;
    let command_id = client.session_mut().next_command_id();
    let session = *client.join_snapshot().game_session_id.as_bytes();
    let result = super::full_row_w05c::talk(client, npc, text).await?;
    let delta = client.session_mut().read_gated_delta(domain, 1).await?;
    if delta.server_sequence <= result {
        return Err(format!("W05c {text}: delta did not follow fresh result {result}").into());
    }
    capture(capture_root, capture_name, &delta.payload)?;
    capture(
        capture_root,
        &format!("{capture_name}.json"),
        &serde_json::to_vec(&(
            session,
            command_id,
            result,
            delta.server_sequence,
            delta.base_revision,
            delta.new_revision,
        ))?,
    )?;
    Ok((delta.server_sequence, delta.payload))
}

// TibiaWiki Brasil, Rashid, oldid 416625 (sell to Rashid, gold per item).
// Item names are reconciled to their Tibia item IDs before resolving wire refs.
pub(super) fn assert_global_offers(window: &service::NpcTradeWindow) -> TestResult {
    let index = provisioning::item_index()?;
    let mut expected = Vec::new();
    let mut actual = Vec::new();
    for line in include_str!("w05c_rashid_global_offers.txt").lines() {
        let (id, price) = line.split_once(' ').ok_or("invalid Global Rashid offer")?;
        let reference = provisioning::item_reference(&index, id.parse()?)?.get();
        expected.push((reference, price.parse::<u32>()?));
    }
    for offer in &window.offers {
        if offer.side != service::NpcTradeSide::Sell || offer.count != 1 {
            return Err(
                format!("W05c Global Rashid only buys single-unit quotes: {offer:?}").into(),
            );
        }
        actual.push((offer.item_definition_ref, offer.unit_price));
    }
    expected.sort_unstable();
    actual.sort_unstable();
    if actual != expected {
        let missing = expected
            .iter()
            .filter(|offer| !actual.contains(offer))
            .collect::<Vec<_>>();
        let extra = actual
            .iter()
            .filter(|offer| !expected.contains(offer))
            .collect::<Vec<_>>();
        return Err(format!(
            "W05c Global Rashid offers expected={} observed={} missing={missing:?} extra={extra:?}",
            expected.len(),
            actual.len()
        )
        .into());
    }
    Ok(())
}

pub(super) fn fresh_capture_directory(full: bool) -> TestResult<std::path::PathBuf> {
    let batch = std::env::var("OTERYN_E2E_ROW_BATCH")?;
    if batch != "all"
        && !batch.split_once(':').is_some_and(|(start, length)| {
            [start, length].into_iter().all(|value| {
                (1..=7).contains(&value.len()) && value.bytes().all(|byte| byte.is_ascii_digit())
            })
        })
    {
        return Err("W05c client capture: batch spelling is unsupported by replay selector".into());
    }
    let root = std::env::var_os("E2E_ALL_CAPTURE_DIR")
        .ok_or("W05c capture: E2E_ALL_CAPTURE_DIR is missing")?;
    let mut root = std::path::PathBuf::from(root);
    if full {
        root.push("w05c-full");
        std::fs::create_dir(&root)?;
    }
    root.push("w05c");
    std::fs::create_dir(&root)?;
    Ok(root)
}

pub(super) fn completed_capture(root: &Path, row: &str) -> TestResult {
    let mut digest = Sha256::new();
    for name in [
        "w05c-capabilities.json",
        "w05c-conversation.bin.json",
        "w05c-conversation.bin",
        "w05c-window.bin.json",
        "w05c-window.bin",
    ] {
        let bytes = std::fs::read(root.join(name))?;
        digest.update((bytes.len() as u64).to_be_bytes());
        digest.update(bytes);
    }
    let digest: String = digest
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    evidence(&format!(
        "e2e_capture scenario={row} status=CAPTURED sha256={digest}"
    ));
    Ok(())
}

pub(super) fn captured_window(
    client: &mut DevClientSession,
    root: &Path,
    bytes: &[u8],
) -> TestResult<service::NpcTradeWindow> {
    let selected: Vec<_> = [
        service::CAPABILITY_NPC_SERVICE_V1,
        oteryn_protocol_oteryn::npc_shop::CAPABILITY_NPC_SHOP_V1,
        oteryn_protocol_oteryn::trade_details::CAPABILITY_TRADE_DETAILS_V1,
    ]
    .into_iter()
    .filter(|&capability| client.session_mut().is_selected(capability))
    .collect();
    capture(
        root,
        "w05c-capabilities.json",
        &serde_json::to_vec(&selected)?,
    )?;
    let trade_details =
        selected.contains(&oteryn_protocol_oteryn::trade_details::CAPABILITY_TRADE_DETAILS_V1);
    let window = service::decode_npc_trade_window_for(bytes, trade_details)
        .map_err(|error| format!("trade window payload: {error:?}"))?;
    assert_global_offers(&window)?;
    Ok(window)
}

async fn journey(clients: &SeamClients<'_>) -> TestResult {
    let capture_root = fresh_capture_directory(false)?;
    let capture_root = capture_root.as_path();
    let bytes = std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?;
    let pin = serde_json::from_slice(&std::fs::read(required("NODE_BOOT_WORLD_PIN")?)?)?;
    let world = load_world(
        bytes,
        &pin,
        WorldId::decode(&clients.world)?,
        ChannelId::decode(&clients.channel)?,
    )?;
    let target = super::full_row_w05c::weekday_tile(clients).await?;
    let dedicated =
        character_prep::dedicated_character(clients, "NODE_BOOT_W05C_CLIENT_ACCOUNT").await?;
    let clients = &dedicated.clients(clients);
    let mut client = super::full_row_w05c::admit_weekday(clients, world, target, 0x08).await?;
    super::full_row_w05c::earn_deer_trophy(&mut client).await?;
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
    super::full_row_w05c::assert_global_greeting(clients, actor, &conversation).await?;
    super::full_row_w05c::check_events(&mut client, None)?;
    super::full_row_w05c::assert_unrecognized_refusal(clients, &mut client, actor).await?;
    super::full_row_w05c::start_trader_missions(clients, &mut client, actor).await?;
    super::full_row_w05c::recognize_trader(clients, &mut client, actor).await?;
    let items = super::full_row_w05c::durable_items(clients).await?;
    let inventory = super::full_row_w05c::inventory_contents(&client)?;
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
    let window = captured_window(&mut client, capture_root, &window_bytes)?;
    if window.open.map(|open| open.0) != Some(actor) {
        return Err("W05c client capture: trade window belongs to another NPC".into());
    }
    super::full_row_w05c::check_events(&mut client, Some(window_sequence))?;
    let first_session = client.join_snapshot().game_session_id;
    let saved = tile(client.world_spatial().actor_position)?;
    super::full_row_w05c::logout(&mut client, clients.url).await?;
    drop(client);
    let mut fresh = connect_character(clients, 0x09, 0).await?;
    if fresh.join_snapshot().game_session_id == first_session
        || tile(fresh.world_spatial().actor_position)? != saved
        || !super::full_row_w05c::recognized_trader(clients).await?
        || super::full_row_w05c::durable_items(clients).await? != items
        || super::full_row_w05c::inventory_contents(&fresh)? != inventory
    {
        return Err(
            "W05c client: relog changed position, trader recognition, or durable items".into(),
        );
    }
    let actor = super::full_row_w05c::approach(&mut fresh, world, target).await?;
    let reopened = super::full_row_w05c::open_trade(clients, &mut fresh, actor).await?;
    assert_global_offers(&reopened)?;
    super::full_row_w05c::logout(&mut fresh, clients.url).await?;
    if super::full_row_w05c::durable_items(clients).await? != items
        || super::full_row_w05c::recognition_receipts(clients).await? != 1
        || super::full_row_w05c::recognition_achievements(clients).await? != 1
    {
        return Err("W05c client: final logout changed durable items or recognition grants".into());
    }
    completed_capture(capture_root, "W05c.client")
}

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    match verdict::indexed_timeout(
        Duration::from_secs(1_800),
        verdict::observe(journey(clients)),
    )
    .await
    {
        Ok(Ok(())) => {}
        Ok(Err(error)) => evidence(&format!(
            "e2e_all scenario=W05c.client status=FAIL evidence={error}"
        )),
        Err(_) => evidence("e2e_all scenario=W05c.client status=FAIL evidence=timeout"),
    }
}
