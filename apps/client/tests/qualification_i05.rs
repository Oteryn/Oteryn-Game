//! Live native-client replay for the I05 equip transformation.
use oteryn_client::play::{play_channel, run_session};
use oteryn_client_ui::inventory::movement::DragItem;
use oteryn_session::test_support::wire;
use std::{error::Error, time::Duration};
use tokio::io::AsyncWriteExt as _;
use wire::item_view::{self, EquipmentSlot, ItemMoveDestination};

type TestResult<T = ()> = Result<T, Box<dyn Error>>;

#[test]
#[ignore = "requires a fresh I05 node-boot capture"]
fn i05_replays_live_equipment_drag() -> TestResult {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| -> Result<(), String> {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|error| error.to_string())?
                .block_on(async { tokio::time::timeout(Duration::from_secs(10), replay()).await })
                .map_err(|error| error.to_string())?
                .map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "I05 replay thread panicked")??;
    Ok(())
}

async fn replay() -> TestResult {
    let path = std::env::var_os("I05_REPLAY_CAPTURE").ok_or("I05 capture path missing")?;
    let metadata = std::fs::symlink_metadata(&path)?;
    if !metadata.is_file() {
        return Err("I05 replay requires a regular capture file".into());
    }
    let bytes = std::fs::read(path)?;
    let (header, mut wire_bytes) = bytes
        .split_at_checked(40)
        .ok_or("I05 capture header missing")?;
    let character = oteryn_session::CharacterId::decode(&header[..16])?;
    let session_id = wire::GameSessionId::decode(&header[16..32])?;
    let base = u32::from_be_bytes(header[32..36].try_into()?);
    let active = u32::from_be_bytes(header[36..40].try_into()?);
    assert_ne!(base, active);
    let captured_command = oteryn_session::read_frame(&mut wire_bytes).await?;

    let admission_start = wire_bytes;
    let generation = loop {
        let frame = oteryn_session::read_frame(&mut wire_bytes).await?;
        let envelope = wire::decode_wire_envelope(&frame)?;
        if envelope.message_type() == wire::MessageType::SnapshotCommit {
            break envelope.connection_generation();
        }
    };
    assert!(
        !wire_bytes.is_empty(),
        "I05 capture has no post-command frames"
    );

    let (stream, mut peer) = tokio::io::duplex(65_536);
    let admission_bytes = &admission_start[..admission_start.len() - wire_bytes.len()];
    let (admission, sent) = tokio::join!(
        oteryn_session::Session::admit(
            stream,
            oteryn_session::Admission {
                appearance_items: None,
                schema_revision: 1,
                character_id: character,
                admission_material: b"offline",
                client_build_id: "oteryn-dev-client/world-qualification",
                supported_capabilities: oteryn_session::CLIENT_SUPPORTED_CAPABILITIES,
                deadline: Duration::from_secs(5),
            }
        ),
        peer.write_all(admission_bytes),
    );
    sent?;
    let session = admission?;
    assert_eq!(session.join_snapshot().game_session_id, session_id);
    let command = wire::decode_wire_envelope(&captured_command)?;
    let command_session = session
        .activity_scope()
        .map(|_| session_id.as_bytes().as_slice());
    if command.client_command_session_id()? != command_session {
        return Err("I05 command belongs to a different session".into());
    }
    let (expected_inventory, command_id, inventory_sequence) = captured_inventory(
        wire_bytes,
        generation,
        session.last_server_sequence(),
        &command,
    )
    .await?;
    let bootstrap = oteryn_session::read_frame(&mut peer).await?;
    assert_eq!(
        wire::decode_wire_envelope(&bootstrap)?.message_type(),
        wire::MessageType::ClientBootstrap
    );

    let (link, commands, outbox) = play_channel();
    let player = tokio::spawn(run_session(session, commands, outbox));
    let initial = loop {
        if let Some(inventory) = link.inventory_panel().inventory {
            break inventory;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    };
    let source = initial
        .entries
        .iter()
        .filter(|item| item.item_definition_ref.get() == base)
        .copied()
        .collect::<Vec<_>>();
    let [source] = source.as_slice() else {
        return Err("I05 initial panel must show exactly one inactive ring".into());
    };
    assert_eq!(source.count.get(), 1);
    assert_eq!(source.appearance_id, 3051);
    let destination = ItemMoveDestination::Equipment(EquipmentSlot::Ring);
    let slot = || {
        link.equipment_slots()
            .into_iter()
            .find(|slot| slot.destination == destination)
    };
    assert_eq!(
        slot().ok_or("I05 native ring slot missing")?.text(),
        "Ring: empty"
    );
    assert!(link.inventory_select(source.handle));
    assert_eq!(
        link.inventory_panel().selected_item().as_ref(),
        Some(source)
    );
    assert!(link.item_drag_begin(DragItem {
        equipped: false,
        handle: source.handle,
        count: 1
    }));
    link.item_drag_drop(Some(destination));
    assert_eq!(
        oteryn_session::read_frame(&mut peer).await?,
        captured_command
    );
    peer.write_all(wire_bytes).await?;

    let equipped = loop {
        let ring = slot().ok_or("I05 native ring slot missing after command")?;
        if let Some(item) = ring.item {
            assert_eq!(ring.text(), format!("Ring: {active} ×1"));
            break item;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    };
    assert_eq!(equipped.handle, source.handle);
    assert_eq!(equipped.item_definition_ref.get(), active);
    assert_eq!(equipped.count.get(), 1);
    assert_eq!(equipped.appearance_id, 3088);
    let final_inventory = link
        .inventory_panel()
        .inventory
        .ok_or("I05 final panel missing")?;
    assert_eq!(final_inventory, expected_inventory);
    assert_eq!(final_inventory.main_backpack, initial.main_backpack);
    let ring_items = final_inventory
        .main_backpack
        .iter()
        .chain(&final_inventory.entries)
        .chain(final_inventory.equipment.iter().map(|slot| &slot.item))
        .filter(|item| {
            item.handle == source.handle
                || matches!(item.appearance_id, 3051 | 3088)
                || [base, active].contains(&item.item_definition_ref.get())
        })
        .copied()
        .collect::<Vec<_>>();
    assert_eq!(ring_items, [equipped]);
    assert_eq!(
        final_inventory
            .equipment
            .iter()
            .filter(|slot| slot.slot == EquipmentSlot::Ring)
            .count(),
        1
    );
    assert_eq!(
        final_inventory.entries,
        initial
            .entries
            .iter()
            .filter(|item| item.handle != source.handle)
            .copied()
            .collect::<Vec<_>>()
    );
    assert_eq!(
        final_inventory
            .equipment
            .iter()
            .filter(|item| item.slot != EquipmentSlot::Ring)
            .copied()
            .collect::<Vec<_>>(),
        initial.equipment
    );
    assert!(link.inventory_panel().selected_item().is_none());
    println!(
        "I05_REPLAY status=PASS session={session_id:?} command_id={command_id} inventory_sequence={inventory_sequence} handle={}",
        source.handle
    );
    player.abort();
    Ok(())
}

async fn captured_inventory(
    mut bytes: &[u8],
    generation: u64,
    mut sequence: u64,
    command: &wire::WireEnvelopeView<'_>,
) -> TestResult<(item_view::CharacterInventory, u64, u64)> {
    let command = command.client_command(generation)?;
    assert_eq!(
        command.command_type,
        item_view::COMMAND_TYPE_ITEM_MOVE_INTENT
    );
    let mut result_sequence = None;
    while !bytes.is_empty() {
        let raw = oteryn_session::read_frame(&mut bytes).await?;
        let frame = wire::decode_wire_envelope(&raw)?;
        assert_eq!(frame.connection_generation(), generation);
        if frame.message_type() == wire::MessageType::LivenessProbe {
            continue;
        }
        sequence = sequence
            .checked_add(1)
            .ok_or("I05 server sequence overflow")?;
        assert_eq!(frame.server_sequence(), sequence);
        match frame.message_type() {
            wire::MessageType::CommandResult => {
                assert!(result_sequence.replace(sequence).is_none());
                let reply = wire::decode_command_result(frame.payload())?;
                assert_eq!(reply.command_id, command.command_id);
                assert_eq!(reply.status, wire::CommandStatus::Accepted);
                assert_eq!(
                    item_view::decode_item_move_result(reply.payload)
                        .map_err(|error| format!("I05 invalid move result: {error:?}"))?,
                    item_view::ItemMoveOutcome::Moved
                );
            }
            wire::MessageType::StateDelta => {
                let delta = wire::decode_state_delta(frame.payload())?;
                assert!(!matches!(
                    delta.domain_id,
                    item_view::STATE_DOMAIN_OPEN_CONTAINER
                        | wire::container_tree::STATE_DOMAIN_CONTAINER_VIEWS
                ));
                if delta.domain_id == item_view::STATE_DOMAIN_CHARACTER_INVENTORY {
                    assert_eq!(
                        result_sequence.and_then(|id| id.checked_add(1)),
                        Some(sequence)
                    );
                    assert!(
                        bytes.is_empty(),
                        "I05 replay has trailing frames after inventory publication"
                    );
                    let inventory = item_view::decode_character_inventory_with_appearances(
                        delta.payload,
                        true,
                        true,
                    )
                    .map_err(|error| format!("I05 invalid inventory delta: {error:?}"))?;
                    return Ok((inventory, command.command_id, sequence));
                }
            }
            _ => {}
        }
    }
    Err("I05 replay is missing the inventory publication".into())
}
