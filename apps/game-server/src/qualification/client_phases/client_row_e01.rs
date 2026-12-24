//! E01 client replay capture: real NPC dialogue, trade-window, and shop-result payloads.
use super::*;
use oteryn_dev_client::{DevClientSession, EntityKind, EntityRef};
use oteryn_protocol_oteryn::{npc_service as service, npc_shop as shop};

fn capture(name: &str, bytes: &[u8]) {
    let Some(root) = std::env::var_os("E2E_ALL_CAPTURE_DIR") else {
        return;
    };
    if let Err(error) = std::fs::write(Path::new(&root).join(name), bytes) {
        evidence(&format!("E01_CLIENT_CAPTURE_WRITE_ERROR file={name} error={error}"));
    }
}

/// `npc_command.rs` answers a line that met the busy durable holder with this text.
const SERVICE_BUSY: &str = "I cannot check your request right now. Please try again.";

async fn speak(client: &mut DevClientSession, npc: EntityRef, text: &str) -> TestResult {
    // The server asks the player to repeat a line that met the busy durable holder.
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    loop {
        tokio::time::sleep(Duration::from_millis(260)).await;
        let disposition = oteryn_dev_client::client_runtime::npc_shop::talk(
            client.session_mut(),
            &service::NpcTalkIntent {
                npc_actor: npc,
                text: text.into(),
            },
        )
        .await?;
        match disposition {
            service::NpcIntentDisposition::Ok => return Ok(()),
            service::NpcIntentDisposition::RateLimited
                if tokio::time::Instant::now() < deadline => {}
            _ => return Err(format!("talk {text} refused: {disposition:?}").into()),
        }
    }
}

pub(super) async fn open_trade(
    client: &mut DevClientSession,
    npc: EntityRef,
) -> TestResult<Vec<u8>> {
    speak(client, npc, "trade").await?;
    // A trade window may be opened without an accompanying spoken reply.
    Ok(client
        .session_mut()
        .read_gated_delta(service::STATE_DOMAIN_NPC_TRADE_WINDOW, 1)
        .await?
        .payload)
}

pub(super) async fn talk(
    client: &mut DevClientSession,
    npc: EntityRef,
    text: &str,
    capture_name: Option<&str>,
) -> TestResult<service::NpcConversation> {
    speak(client, npc, text).await?;
    loop {
        let delta = client
            .session_mut()
            .read_gated_delta(service::STATE_DOMAIN_NPC_CONVERSATION, 1)
            .await?;
        let conversation = service::decode_npc_conversation(&delta.payload)
            .map_err(|error| format!("conversation payload: {error:?}"))?;
        // The answer to a refused attempt of this or an earlier line.
        if conversation.lines == [SERVICE_BUSY] {
            continue;
        }
        if let Some(name) = capture_name {
            capture(name, &delta.payload);
        }
        return Ok(conversation);
    }
}

async fn journey(clients: &SeamClients<'_>) -> TestResult<String> {
    let bytes = std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?;
    let metadata = oteryn_world_bundle::bundle::visit(&bytes, |_, _| Ok(()))?;
    let pin = serde_json::from_slice(&std::fs::read(required("NODE_BOOT_WORLD_PIN")?)?)?;
    let world = load_world(
        bytes,
        &pin,
        WorldId::decode(&clients.world)?,
        ChannelId::decode(&clients.channel)?,
    )?;
    let mut client = connect_character(clients, 0xe1, 1).await?;
    let sam = metadata
        .npcs
        .npcs
        .iter()
        .find(|npc| npc.key == "oteryn:npc.sam")
        .ok_or("E01 client capture: Sam absent")?;
    let path = route(world, tile(client.world_spatial().actor_position)?, |at| {
        sam.placements.iter().any(|place| {
            place.floor == at.floor && at.x.abs_diff(place.x).max(at.y.abs_diff(place.y)) <= 3
        })
    })
    .ok_or("E01 client capture: Sam unreachable")?;
    walk(&mut client, world, &path).await?;
    let actor = client
        .world_entities()
        .and_then(|entities| {
            entities.iter().find(|entity| {
                entity.kind == EntityKind::Npc
                    && sam.placements.iter().any(|place| {
                        entity.position.x == i32::from(place.x)
                            && entity.position.y == i32::from(place.y)
                            && entity.position.floor == -i16::from(place.floor)
                    })
            })
        })
        .map(|entity| entity.entity)
        .ok_or("E01 client capture: Sam not visible")?;
    let greeting = talk(&mut client, actor, "hi", Some("e01-conversation.bin")).await?;
    let window_payload = open_trade(&mut client, actor).await?;
    capture("e01-capabilities.txt", &client_npc_shop::capture_capabilities(client.selected_capabilities()));
    capture("e01-window.bin", &window_payload);
    let window = qualification_npc_trade_window(
        &window_payload,
        client.selected_capabilities(),
    )
        .map_err(|error| format!("trade window payload: {error:?}"))?;
    let (index, offer) = window
        .offers
        .iter()
        .enumerate()
        .find(|(_, offer)| offer.side == service::NpcTradeSide::Buy)
        .ok_or("E01 client capture: no buy offer")?;
    let intent = shop::NpcShopIntent {
        npc_actor: actor,
        catalogue_revision: window.open.ok_or("E01 client capture: window closed")?.1,
        offer_index: u32::try_from(index)?,
        side: offer.side,
        action: shop::NpcShopAction::Look,
        expected_unit_price: offer.unit_price,
    };
    let payload = shop::encode_npc_shop_intent(&intent)
        .map_err(|error| format!("look encode: {error:?}"))?;
    let reply = client
        .session_mut()
        .gated_command(shop::CAPABILITY_NPC_SHOP_V1, shop::COMMAND_TYPE_NPC_SHOP, &payload)
        .await?;
    capture("e01-look.bin", &reply.payload);
    let look = shop::decode_npc_shop_result(&reply.payload)
        .map_err(|error| format!("look payload: {error:?}"))?;

    // The same real server conversation payload is the client seam for deposit, withdraw,
    // and transfer replies. E2EF20 independently drives the durable bank mutations; replaying
    // this row proves that the native dialogue reducer displays those server-owned lines.
    let expected = format!(
        "conversation_open={}\nconversation_lines={}\noffers={}\nlook={}\n",
        greeting.open.is_some(),
        greeting.lines.join("|"),
        window.offers.len(),
        look.look_text
    );
    capture("e01-expected.txt", expected.as_bytes());
    Ok(expected)
}

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    if std::env::var_os("E2E_ALL_CAPTURE_DIR").is_none() {
        return;
    }
    match verdict::indexed_timeout(Duration::from_secs(90), verdict::observe(journey(clients))).await {
        Ok(Ok(expected)) => evidence(&format!(
            "e2e_all scenario=E01.client status=CAPTURED evidence={expected:?}"
        )),
        Ok(Err(error)) => evidence(&format!(
            "e2e_all scenario=E01.client status=FAIL evidence={error}"
        )),
        Err(_) => evidence("e2e_all scenario=E01.client status=FAIL evidence=timeout"),
    }
}
