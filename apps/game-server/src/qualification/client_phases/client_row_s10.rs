//! S10 client replay capture: today's Rashid placement as an ordinary player. The driver walks
//! to the authored Rashid actor, says `hi` then `trade`, asserts the accepted dispositions, and
//! writes the raw conversation and trade-window delta payloads (`Session::read_gated_delta`)
//! that the session replay consumes (`crates/session/src/tests/e2e_s10.rs`). It buys nothing.
use super::*;
use oteryn_dev_client::{DevClientSession, EntityRef};
use oteryn_protocol_oteryn::npc_service as wire;

fn capture(name: &str, bytes: &[u8]) {
    let Some(root) = std::env::var_os("E2E_ALL_CAPTURE_DIR") else {
        return;
    };
    if let Err(error) = std::fs::write(Path::new(&root).join(name), bytes) {
        evidence(&format!(
            "S10_CLIENT_CAPTURE_WRITE_ERROR file={name} error={error}"
        ));
    }
}

fn identity(npc: EntityRef) -> String {
    let hex: String = npc
        .identity
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    format!("{hex}:{}", npc.generation)
}

async fn talk(
    client: &mut DevClientSession,
    npc: EntityRef,
    text: &str,
    previous: &mut Option<u64>,
) -> TestResult<(String, u64)> {
    tokio::time::sleep(Duration::from_millis(260)).await;
    let payload = wire::encode_npc_talk_intent(&wire::NpcTalkIntent {
        npc_actor: npc,
        text: text.into(),
    })
    .map_err(|error| format!("step={text} encode: {error:?}"))?;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    let reply = loop {
        let reply = client
            .session_mut()
            .gated_command(
                wire::CAPABILITY_NPC_SERVICE_V1,
                wire::COMMAND_TYPE_NPC_TALK_INTENT,
                &payload,
            )
            .await?;
        if reply.status != CommandStatus::Accepted {
            return Err(format!("step={text} command status {:?}", reply.status).into());
        }
        let disposition = wire::decode_npc_intent_result(&reply.payload)
            .map_err(|error| format!("step={text} result: {error:?}"))?;
        if disposition == wire::NpcIntentDisposition::RateLimited
            && tokio::time::Instant::now() < deadline
        {
            client.service_liveness(Duration::from_millis(50)).await?;
            client.take_events();
            continue;
        }
        if disposition != wire::NpcIntentDisposition::Ok {
            return Err(format!("step={text} observed {disposition:?}").into());
        }
        break reply;
    };
    let delta = loop {
        let delta = client
            .session_mut()
            .read_gated_delta(wire::STATE_DOMAIN_NPC_CONVERSATION, 1)
            .await?;
        if delta.server_sequence > reply.server_sequence {
            break delta;
        }
    };
    if previous.is_some_and(|new| new != delta.base_revision) {
        return Err(format!(
            "step={text} conversation revision gap at {}",
            delta.base_revision
        )
        .into());
    }
    *previous = Some(delta.new_revision);
    let conversation = wire::decode_npc_conversation(&delta.payload)
        .map_err(|error| format!("step={text} conversation: {error:?}"))?;
    if conversation.open.map(|(actor, _)| actor) != Some(npc) || conversation.lines.is_empty() {
        return Err(format!("step={text} different conversation {conversation:?}").into());
    }
    capture(&format!("s10-{text}-conversation.bin"), &delta.payload);
    Ok((
        format!(
            "{text}\t{}\t{}\t{}\t{}\t{}\t{}\n",
            wire::STATE_DOMAIN_NPC_CONVERSATION,
            delta.server_sequence,
            delta.base_revision,
            delta.new_revision,
            identity(npc),
            conversation.lines.join("\u{1f}")
        ),
        reply.server_sequence,
    ))
}

async fn journey(clients: &SeamClients<'_>) -> TestResult<String> {
    let bytes = std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?;
    let pin = serde_json::from_slice(&std::fs::read(required("NODE_BOOT_WORLD_PIN")?)?)?;
    let world = load_world(
        bytes,
        &pin,
        WorldId::decode(&clients.world)?,
        ChannelId::decode(&clients.channel)?,
    )?;
    // Rashid stands at today's weekday destination, not at his compiled placement.
    let elapsed = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?;
    let target = super::full_row_w05c::destination_tile(
        oteryn_gameplay_entities::rashid_schedule::destination_at(i64::try_from(
            elapsed.as_millis(),
        )?),
    );
    // Rashid's weekday stop has no walking route from town, so the capture starts beside it.
    let beside = super::character_prep::interaction_start(world, target, 3)
        .ok_or_else(|| format!("no walkable start beside Rashid at {target:?}"))?;
    reset_core_fixture_position(
        clients,
        ActorPosition {
            x: i32::from(beside.x),
            y: i32::from(beside.y),
            floor: -i16::from(beside.floor),
        },
    )
    .await?;
    let mut client = connect_character(clients, 0x42, 1).await?;
    let actor = super::full_row_w05c::approach(&mut client, world, target).await?;
    let mut previous = None;
    let result: TestResult<String> = async {
        let (mut expected, _) = talk(&mut client, actor, "hi", &mut previous).await?;
        let (line, reply_sequence) = talk(&mut client, actor, "trade", &mut previous).await?;
        expected.push_str(&line);
        let window_delta = loop {
            let delta = client
                .session_mut()
                .read_gated_delta(wire::STATE_DOMAIN_NPC_TRADE_WINDOW, 1)
                .await?;
            if delta.server_sequence > reply_sequence {
                break delta;
            }
        };
        let window =
            qualification_npc_trade_window(&window_delta.payload, client.selected_capabilities())
                .map_err(|error| format!("step=trade window: {error:?}"))?;
        let revision = match window.open {
            Some((opened, revision)) if opened == actor => revision,
            other => return Err(format!("step=trade window opened {other:?}").into()),
        };
        if window.offers.is_empty()
            || window
                .offers
                .iter()
                .any(|offer| offer.count == 0 || offer.unit_price == 0)
        {
            return Err(format!("step=trade window offers {:?}", window.offers).into());
        }
        let mut lines = vec![format!("revision={revision}")];
        for offer in &window.offers {
            lines.push(format!(
                "{:?} {} x{} @{}",
                offer.side, offer.item_definition_ref, offer.count, offer.unit_price
            ));
        }
        capture(
            "s10-capabilities.txt",
            &client_npc_shop::capture_capabilities(client.selected_capabilities()),
        );
        capture("s10-trade-window.bin", &window_delta.payload);
        expected.push_str(&format!(
            "trade\t{}\t{}\t{}\t{}\t{}\t{}\n",
            wire::STATE_DOMAIN_NPC_TRADE_WINDOW,
            window_delta.server_sequence,
            window_delta.base_revision,
            window_delta.new_revision,
            identity(actor),
            lines.join("\u{1f}")
        ));
        capture("s10-expected.txt", expected.as_bytes());
        Ok(format!("offers={}", window.offers.len()))
    }
    .await;
    let _ = client.session_mut().logout().await;
    result
}

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    if std::env::var_os("E2E_ALL_CAPTURE_DIR").is_none() {
        return;
    }
    let outcome =
        verdict::indexed_timeout(Duration::from_secs(120), verdict::observe(journey(clients)))
            .await;
    let restored = reset_core_fixture_position(
        clients,
        ActorPosition {
            x: i32::from(TOWN.x),
            y: i32::from(TOWN.y),
            floor: -i16::from(TOWN.floor),
        },
    )
    .await;
    if let Err(error) = restored {
        evidence(&format!(
            "ROW_FIXTURE_RESTORE_ERROR row=S10.client error={error}"
        ));
    }
    match outcome {
        Ok(Ok(observed)) => evidence(&format!(
            "e2e_all scenario=S10.client status=CAPTURED evidence={observed}"
        )),
        Ok(Err(error)) => evidence(&format!(
            "e2e_all scenario=S10.client status=FAIL evidence={}",
            error.to_string().replace(' ', "_")
        )),
        Err(_) => evidence("e2e_all scenario=S10.client status=FAIL evidence=timeout"),
    }
}
