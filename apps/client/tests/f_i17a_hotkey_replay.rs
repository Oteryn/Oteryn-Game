//! Replays a Moved result and inventory delta through the native play session.
use oteryn_client::play::{play_channel, run_session};
use oteryn_input_actions::{ButtonState, KeyCode, Modifiers, NormalizedInputEvent};
use oteryn_protocol_oteryn::{self as wire, container_tree, hotkey_equip, item_view};
use oteryn_session::{Admission, Session, read_frame, write_frame};
use std::time::Duration;
use tokio::io::DuplexStream;

type Error = Box<dyn std::error::Error + Send + Sync>;
const CAPS: &[u32] = &[4, 12, 14, 179, 180, 485];
const DEFINITION: u32 = 256;
const MOVED: &[u8] = &[8, 1];

fn inventory_fixture(equipped: bool) -> Result<Vec<u8>, Error> {
    let item = item_view::ItemEntry {
        appearance_id: 0,
        handle: 2_u64.try_into()?,
        item_definition_ref: DEFINITION.try_into()?,
        count: 1_u32.try_into()?,
        sub_type: 0,
    };
    item_view::encode_character_inventory_with_equip_drop(
        &item_view::CharacterInventory {
            main_backpack: Some(item_view::ItemEntry {
                handle: 1_u64.try_into()?,
                item_definition_ref: 128_u32.try_into()?,
                ..item
            }),
            entries: if equipped { vec![] } else { vec![item] },
            equipment: if equipped {
                vec![item_view::EquippedItem {
                    slot: item_view::EquipmentSlot::Ring,
                    item,
                }]
            } else {
                vec![]
            },
        },
        true,
    )
    .map_err(|error| format!("{error:?}").into())
}

fn id(marker: u8) -> [u8; 16] {
    let mut bytes = [marker; 16];
    bytes[6] = 0x70;
    bytes[8] = 0x80;
    bytes
}

#[test]
fn recorded_hotkey_move_equips_the_item_and_unblocks_the_binding() -> Result<(), Error> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?
                .block_on(async { tokio::time::timeout(Duration::from_secs(10), replay()).await? })
        })?
        .join()
        .map_err(|_| "hotkey replay thread panicked")?
}

async fn replay() -> Result<(), Error> {
    let (client, mut peer) = tokio::io::duplex(64 * 1024);
    let (session, bootstrap) = tokio::join!(
        Session::admit(
            client,
            Admission {
                appearance_items: None,
                schema_revision: 1,
                character_id: wire::CharacterId::decode(&id(4))?,
                admission_material: b"hotkey-replay",
                client_build_id: "native-hotkey-replay",
                supported_capabilities: CAPS,
                deadline: Duration::from_secs(5),
            },
        ),
        serve_snapshot(&mut peer)
    );
    bootstrap?;
    let (link, commands, outbox) = play_channel();
    let worker = tokio::spawn(run_session(session?, commands, outbox));
    let ring_slot = || {
        link.equipment_slots()
            .into_iter()
            .find(|slot| {
                slot.destination
                    == item_view::ItemMoveDestination::Equipment(item_view::EquipmentSlot::Ring)
            })
            .ok_or("visible ring slot")
    };
    while !link.hotkey_equip_panel().selected {
        tokio::task::yield_now().await;
    }
    assert!(link.hotkey_equip_assign(0, DEFINITION));
    let key = [NormalizedInputEvent::Key {
        code: KeyCode::new(58)?,
        state: ButtonState::Pressed,
        modifiers: Modifiers::NONE,
        repeat: false,
    }];
    assert!(link.hotkey_equip_input(&key));
    assert!(link.hotkey_equip_panel().pending);
    assert!(ring_slot()?.available);
    assert_eq!(ring_slot()?.item, None);

    let frame = read_frame(&mut peer).await?;
    let command = wire::decode_wire_envelope(&frame)?.client_command(1)?;
    assert_eq!(command.command_id, 1);
    assert_eq!(
        command.command_type,
        hotkey_equip::COMMAND_TYPE_HOTKEY_EQUIP
    );
    assert_eq!(
        command.payload,
        [&DEFINITION.to_be_bytes()[..], &[0]].concat()
    );

    write_frame(
        &mut peer,
        &wire::encode_command_result(
            1,
            2,
            command.command_id,
            wire::CommandStatus::Accepted,
            MOVED,
        )?,
    )
    .await?;
    write_frame(
        &mut peer,
        &wire::encode_state_delta(
            1,
            3,
            item_view::STATE_DOMAIN_CHARACTER_INVENTORY,
            1,
            2,
            item_view::DELTA_TYPE_CHARACTER_INVENTORY_V1,
            &inventory_fixture(true)?,
        )?,
    )
    .await?;

    while link.hotkey_equip_panel().outcome.is_none() || ring_slot()?.item.is_none() {
        tokio::task::yield_now().await;
    }
    let panel = link.hotkey_equip_panel();
    assert_eq!(panel.outcome, Some(item_view::ItemMoveOutcome::Moved));
    assert!(!panel.pending);
    let ring = ring_slot()?;
    assert!(ring.available);
    let equipped = ring.item.ok_or("equipped ring")?;
    assert_eq!(equipped.item_definition_ref.get(), DEFINITION);
    assert_eq!(equipped.count.get(), 1);
    assert!(link.hotkey_equip_input(&key));
    let second = read_frame(&mut peer).await?;
    let second = wire::decode_wire_envelope(&second)?.client_command(1)?;
    assert_eq!(second.command_id, 2);
    assert_eq!(second.command_type, command.command_type);
    assert_eq!(second.payload, command.payload);
    worker.abort();
    Ok(())
}

async fn serve_snapshot(peer: &mut DuplexStream) -> Result<(), Error> {
    read_frame(peer).await?;
    write_frame(
        peer,
        &wire::encode_server_accepted(&wire::ServerAcceptedValue {
            game_session_id: wire::GameSessionId::decode(&id(1))?,
            world_id: wire::WorldId::decode(&id(2))?,
            channel_id: wire::ChannelId::decode(&id(3))?,
            connection_generation: 1,
            current_server_sequence: 0,
            next_command_id: 1,
            schema_revision: 1,
            selected_capabilities: CAPS,
        })?,
    )
    .await?;
    let spatial =
        wire::world_spatial::encode_world_spatial(&wire::world_spatial::WorldSpatialObservation {
            content_generation: [1; 32],
            actor_position: wire::world_spatial::ActorPosition {
                x: 100,
                y: 200,
                floor: 0,
            },
        });
    let overlay = wire::world_object::encode_world_object_overlay_snapshot(&[])
        .map_err(|error| format!("{error:?}"))?;
    let containers =
        container_tree::encode_container_views(&container_tree::ContainerViews { views: vec![] })
            .map_err(|error| format!("{error:?}"))?;
    for frame in wire::encode_single_chunk_snapshot(
        1,
        1,
        1,
        &[
            wire::DomainSnapshot {
                domain_id: 1,
                revision: 1,
                snapshot_type: 1,
                payload: &spatial,
            },
            wire::DomainSnapshot {
                domain_id: 2,
                revision: 1,
                snapshot_type: 1,
                payload: &overlay,
            },
            wire::DomainSnapshot {
                domain_id: item_view::STATE_DOMAIN_CHARACTER_INVENTORY,
                revision: 1,
                snapshot_type: 1,
                payload: &inventory_fixture(false)?,
            },
            wire::DomainSnapshot {
                domain_id: container_tree::STATE_DOMAIN_CONTAINER_VIEWS,
                revision: 1,
                snapshot_type: 1,
                payload: &containers,
            },
        ],
    )? {
        write_frame(peer, &frame).await?;
    }
    Ok(())
}
