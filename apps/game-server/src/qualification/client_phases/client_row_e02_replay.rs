//! Replays the captured commands through the shipped dialogue input and panel.
use super::*;
use oteryn_dev_client::{
    client_ui::{inventory::InventoryPanel, npc_dialogue},
    native_session,
};
use oteryn_protocol_oteryn::{self as protocol, MessageType, logout, world_spatial};
use sha2::{Digest, Sha256};

async fn audit_capacity(mut frames: &[u8], metadata: &str) -> TestResult {
    use harness_support::{CapacityAssertions, CapacityChange};
    use protocol::inventory_capacity::{CAPABILITY_INVENTORY_CAPACITY_V1, InventoryCapacity};
    let capacity = metadata
        .lines()
        .find_map(|line| line.strip_prefix("capacity="))
        .ok_or("missing committed E02 capacity")?;
    let [total, carried, sequence]: [u64; 3] = capacity
        .split(',')
        .map(str::parse)
        .collect::<Result<Vec<_>, _>>()?
        .try_into()
        .map_err(|_| "invalid committed capacity")?;
    let accepted = native_session::read_frame(&mut frames).await?;
    let accepted = protocol::decode_wire_envelope(&accepted)?;
    let selected = protocol::decode_server_accepted(accepted.payload())?.selected_capabilities;
    if !selected.contains(&CAPABILITY_INVENTORY_CAPACITY_V1) {
        return Err("E02 admission did not negotiate inventory capacity".into());
    }
    let initial =
        InventoryCapacity::from_carried(total, carried).ok_or("invalid capacity baseline")?;
    let mut audit = CapacityAssertions::new(&selected, initial, carried, sequence)?;
    let mut expected = std::collections::BTreeMap::new();
    let mut count: Option<i64> = None;
    for line in metadata
        .lines()
        .filter_map(|line| line.strip_prefix("checkpoint="))
    {
        let [_, id, gold, platinum, crystal]: [i64; 5] = line
            .split(',')
            .map(str::parse)
            .collect::<Result<Vec<_>, _>>()?
            .try_into()
            .map_err(|_| "invalid E02 checkpoint")?;
        let next = gold + platinum + crystal;
        if let Some(prior) = count
            && prior != next
        {
            if id <= 0
                || expected
                    .insert(u64::try_from(id)?, 10 * (next - prior))
                    .is_some()
            {
                return Err("E02 capacity change lacks a distinct confirmation".into());
            }
        }
        count = Some(next);
    }
    let mut pending: Option<CapacityChange> = None;
    while !frames.is_empty() {
        let body = native_session::read_frame(&mut frames).await?;
        let envelope = protocol::decode_wire_envelope(&body)?;
        match envelope.message_type() {
            MessageType::StateDelta => audit.observe_delta(
                protocol::decode_state_delta(envelope.payload())?,
                envelope.server_sequence(),
                &mut pending,
            )?,
            MessageType::CommandResult => {
                audit.require_admission()?;
                let result = protocol::decode_command_result(envelope.payload())?;
                if pending.is_some() {
                    return Err("E02 capacity publication was deferred past a later command".into());
                }
                if let Some(weight) = expected.remove(&result.command_id) {
                    pending = Some(CapacityChange::from_command(&body, result.command_id, weight)?);
                }
            }
            _ => {}
        }
    }
    audit.require_admission()?;
    if !expected.is_empty() || pending.is_some() {
        return Err("E02 capacity publication missing after a committed command".into());
    }
    Ok(())
}

#[tokio::test]
#[ignore = "requires a fresh E02 node boot capture"]
async fn e02_shipped_client_replay() -> TestResult {
    let variant = std::env::var("E02_LIVE_VARIANT")?;
    if !matches!(variant.as_str(), "client" | "full") {
        return Err("unknown E02 replay variant".into());
    }
    let root = std::path::PathBuf::from(
        std::env::var_os("E02_CAPTURE_DIR").ok_or("missing E02 capture directory")?,
    );
    let read = |extension| std::fs::read(root.join(format!("e02-{variant}.{extension}")));
    let frames = read("frames")?;
    let commands = read("commands")?;
    let metadata = read("txt")?;
    let seal = [&frames, &commands, &metadata]
        .map(|bytes| {
            Sha256::digest(bytes)
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect::<String>()
        })
        .join(",");
    assert_eq!(seal, std::env::var("E02_LIVE_CAPTURE_SEAL")?);
    let metadata = std::str::from_utf8(&metadata)?;
    audit_capacity(&frames, metadata).await?;
    let field = |key: &str| {
        metadata
            .lines()
            .find_map(|line| line.strip_prefix(key))
            .ok_or("missing E02 capture field")
    };
    let binding = format!(
        "session={} sequence={}",
        field("session=")?,
        field("after_sequence=")?
    );
    assert_eq!(binding, std::env::var("E02_LIVE_CAPTURE_BINDING")?);
    let before_logout: u64 = field("after_sequence=")?.parse()?;
    let hex = field("character=")?.replace('-', "");
    if hex.len() != 32 || !hex.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err("invalid E02 character id".into());
    }
    let mut character = [0; 16];
    for (i, byte) in character.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&hex[2 * i..2 * i + 2], 16)?;
    }
    let character_id = crate::foundation::CharacterId::decode(&character)?;
    let refs: [std::num::NonZeroU32; 3] = field("refs=")?
        .split(',')
        .map(str::parse)
        .collect::<Result<Vec<_>, _>>()?
        .try_into()
        .map_err(|_| "invalid E02 coin references")?;
    let mut replies = metadata
        .lines()
        .filter_map(|line| line.strip_prefix("reply="));
    let result = harness_support::replay_production_path(
        &frames,
        &commands,
        native_session::Admission {
            appearance_items: None,
            schema_revision: 1,
            character_id,
            admission_material: b"offline-replay",
            client_build_id: "oteryn-dev-client/world-qualification",
            supported_capabilities: native_session::CLIENT_SUPPORTED_CAPABILITIES,
            deadline: Duration::from_secs(5),
        },
        async |session| {
            assert_eq!(
                uuid_text(session.join_snapshot().game_session_id.as_bytes()),
                field("session=")?
            );
            let mut unread = commands.as_slice();
            let mut dialogue = npc_dialogue::DialoguePanel {
                selected: session.is_selected(wire::CAPABILITY_NPC_SERVICE_V1),
                ..Default::default()
            };
            let mut inventory = InventoryPanel::default();
            let baseline_inventory = unrelated_inventory(
                session
                    .inventory()
                    .cloned()
                    .ok_or("missing replay admission inventory")?,
                refs,
                false,
            );
            match session.read_pushed_event().await? {
                SessionEvent::InventoryCapacity(_) => {}
                event => return Err(format!("unexpected first E02 pushed event: {event:?}").into()),
            }
            let mut balance = None;
            let mut logout_seen = false;
            let mut previous_counts = None;
            while !unread.is_empty() {
                let body = native_session::read_frame(&mut unread).await?;
                let frame = protocol::decode_wire_envelope(&body)?;
                if frame.message_type() == MessageType::LivenessAck {
                    let ack = frame.liveness_ack(frame.connection_generation())?;
                    session.replay_idle_until_probe(ack.probe_id).await?;
                    continue;
                }
                let command = frame.client_command(frame.connection_generation())?;
                assert!(!logout_seen);
                assert_eq!(command.command_id, session.next_command_id());
                match command.command_type {
                    world_spatial::COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT => {
                        let direction = world_spatial::decode_step_intent_selected(
                            session.selected_capabilities(),
                            command.payload,
                        )
                        .map_err(|error| format!("invalid recorded step: {error:?}"))?;
                        assert_eq!(
                            session.step(direction).await?.disposition,
                            StepDisposition::Moved
                        );
                    }
                    wire::COMMAND_TYPE_NPC_TALK_INTENT => {
                        let talk = wire::decode_npc_talk_intent(command.payload)
                            .map_err(|error| format!("invalid recorded talk: {error:?}"))?;
                        let (id, expected, counts): (u64, String, [u64; 3]) = serde_json::from_str(
                            replies.next().ok_or("missing NPC reply expectation")?,
                        )?;
                        assert_eq!(id, command.command_id);
                        let intent =
                            npc_dialogue::request(&mut dialogue, talk.npc_actor, &talk.text)
                                .ok_or("shipped dialogue refused captured input")?;
                        let disposition =
                            oteryn_dev_client::client_runtime::npc_dialogue::send_talk(
                                session, &intent,
                            )
                            .await?;
                        dialogue.result(disposition);
                        assert_eq!(disposition, wire::NpcIntentDisposition::Ok);
                        let mut events = session.take_events();
                        let reply = loop {
                            match session.read_pushed_event().await? {
                                SessionEvent::NpcConversation(delta) => break delta.value,
                                event => events.push(event),
                            }
                        };
                        require_dialogue(&reply, talk.npc_actor, &expected)?;
                        dialogue.apply(reply);
                        assert!(
                            dialogue.visible()
                                && dialogue.open
                                && dialogue.target == Some(talk.npc_actor)
                        );
                        let rendered = npc_dialogue::panel_text(&dialogue);
                        assert_eq!(rendered, expected);
                        if talk.text == "balance" {
                            evidence(&format!(
                                "E02_NATIVE_PANEL variant={variant} npc={:?} balance={rendered:?}",
                                talk.npc_actor
                            ));
                            balance = Some(rendered);
                        }
                        let view = session
                            .inventory()
                            .cloned()
                            .ok_or("replay inventory missing")?;
                        require_coin_appearances(&view, refs)?;
                        assert_eq!(
                            unrelated_inventory(view.clone(), refs, false),
                            baseline_inventory
                        );
                        let mut publications = 0;
                        for event in events {
                            match event {
                                SessionEvent::Inventory(delta) => {
                                    publications += 1;
                                    assert_eq!(delta.value, view);
                                }
                                SessionEvent::NpcConversation(_)
                                | SessionEvent::OpenContainer(_)
                                | SessionEvent::ContainerViews(_) => {
                                    return Err(
                                        format!("unsolicited E02 replay event: {event:?}").into()
                                    );
                                }
                                _ => {}
                            }
                        }
                        let changed = previous_counts.is_some_and(|prior| prior != counts);
                        assert_eq!(publications, usize::from(changed));
                        previous_counts = Some(counts);
                        inventory.apply(Some(view));
                        let mut actual = [0u64; 3];
                        for coin in inventory
                            .rows()
                            .into_iter()
                            .filter(|item| [3031, 3035, 3043].contains(&item.appearance_id))
                        {
                            let denomination = match coin.appearance_id {
                                3031 => 0,
                                3035 => 1,
                                _ => 2,
                            };
                            actual[denomination] += u64::from(coin.count.get());
                            assert!(inventory.select(coin.handle));
                            assert_eq!(inventory.selected_item(), Some(coin));
                            assert_eq!(
                                inventory.text(),
                                format!(
                                    "Selected: {} ×{} (handle {}, subtype {})",
                                    coin.item_definition_ref, coin.count, coin.handle, coin.sub_type
                                )
                            );
                        }
                        assert_eq!(actual, counts);
                    }
                    logout::COMMAND_TYPE_LOGOUT_INTENT => {
                        assert_eq!(session.last_server_sequence(), before_logout);
                        harness_support::asserted_logout_replay(session).await?;
                        logout_seen = true;
                    }
                    other => return Err(format!("unexpected E02 client command {other}").into()),
                }
                for event in session.take_events() {
                    if matches!(
                        event,
                        SessionEvent::Inventory(_)
                            | SessionEvent::NpcConversation(_)
                            | SessionEvent::OpenContainer(_)
                            | SessionEvent::ContainerViews(_)
                    ) {
                        return Err(format!("unsolicited E02 replay event: {event:?}").into());
                    }
                }
                assert!(session.take_duplicate_outcomes().is_empty());
            }
            assert!(logout_seen);
            assert!(replies.next().is_none());
            Ok(balance)
        },
    )
    .await?;
    let expected_balance = if variant == "client" { 0 } else { 9900 };
    assert_eq!(result, Some(balance_line(expected_balance)));
    Ok(())
}
