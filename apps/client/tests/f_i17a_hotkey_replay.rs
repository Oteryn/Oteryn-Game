//! Replays the command-result and inventory payloads captured from the live dispatch test.
use oteryn_client::play::{play_channel, run_session};
use oteryn_input_actions::{ButtonState, KeyCode, Modifiers, NormalizedInputEvent};
use oteryn_protocol_oteryn::{self as wire, container_tree, hotkey_equip, item_view};
use oteryn_session::{Admission, Session, read_frame, write_frame};
use std::time::Duration;
use tokio::io::DuplexStream;

type Error = Box<dyn std::error::Error + Send + Sync>;
const CAPS: &[u32] = &[4, 6, 12, 14, 179, 180, 485];
const DEFINITION: u32 = 30380;
const BEFORE: &[u8] = &[
    10, 8, 8, 1, 16, 239, 128, 1, 24, 1, 18, 8, 8, 2, 16, 239, 128, 1, 24, 1, 18, 8, 8, 3, 16, 172,
    237, 1, 24, 1,
];
const MOVED: &[u8] = &[8, 1];
// The equipped soft boots use the active definition after their timer starts.
const ACTIVE_BOOTS: u32 = 21_336;
const INVENTORY_DELTA: &[u8] = &[
    10, 8, 8, 1, 16, 239, 128, 1, 24, 1, 18, 8, 8, 2, 16, 239, 128, 1, 24, 1, 18, 8, 8, 3, 16, 172,
    237, 1, 24, 1, 26, 12, 8, 7, 18, 8, 8, 4, 16, 216, 166, 1, 24, 1,
];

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
    let feet_slot = || {
        link.equipment_slots()
            .into_iter()
            .find(|slot| {
                slot.destination
                    == item_view::ItemMoveDestination::Equipment(item_view::EquipmentSlot::Feet)
            })
            .ok_or("visible feet slot")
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
    assert!(feet_slot()?.available);
    assert_eq!(feet_slot()?.item, None);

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
            INVENTORY_DELTA,
        )?,
    )
    .await?;

    while link.hotkey_equip_panel().outcome.is_none() || feet_slot()?.item.is_none() {
        tokio::task::yield_now().await;
    }
    let panel = link.hotkey_equip_panel();
    assert_eq!(panel.outcome, Some(item_view::ItemMoveOutcome::Moved));
    assert!(!panel.pending);
    let feet = feet_slot()?;
    assert!(feet.available);
    let equipped = feet.item.ok_or("equipped soft boots")?;
    assert_eq!(equipped.item_definition_ref.get(), ACTIVE_BOOTS);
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
    use wire::world_spatial::{ActorPosition, StepDirection};
    use wire::world_spatial_entities::{
        EntityDetail, EntityKind, EntityRef, WorldSpatialEntitiesSnapshot, WorldSpatialEntity,
        encode_world_spatial_entities_snapshot_with_item_handles,
    };
    let position = ActorPosition {
        x: 100,
        y: 200,
        floor: 0,
    };
    let own_identity = id(5);
    let spatial =
        encode_world_spatial_entities_snapshot_with_item_handles(&WorldSpatialEntitiesSnapshot {
            content_generation: [1; 32],
            actor_position: position,
            own_identity,
            entities: vec![WorldSpatialEntity {
                motion: None,
                display_name: None,
                kind: EntityKind::Player,
                entity: EntityRef {
                    identity: own_identity,
                    generation: 1,
                },
                position,
                detail: EntityDetail::Actor {
                    direction: StepDirection::North,
                    appearance_ref: 1,
                    health_percent: 100,
                },
            }],
        })
        .map_err(|error| format!("{error:?}"))?;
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
                snapshot_type:
                    wire::world_spatial_entities::SNAPSHOT_TYPE_WORLD_SPATIAL_ENTITIES_V2,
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
                payload: BEFORE,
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
