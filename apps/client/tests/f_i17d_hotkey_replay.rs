use oteryn_client::play::{play_channel, run_session};
use oteryn_input_actions::{ButtonState, KeyCode, Modifiers, NormalizedInputEvent};
use oteryn_protocol_oteryn::{
    self as wire,
    item_view::{EquipmentSlot, EquippedItem},
};
use oteryn_session::{
    Admission, CharacterInventory, ItemEntry, ItemMoveOutcome, Session, read_frame, write_frame,
};
use std::time::Duration;
use tokio::io::DuplexStream;

type Error = Box<dyn std::error::Error + Send + Sync>;

// CommandResult envelopes for the typed outcomes of a superseded press, an
// accepted ring equip, and a subsequent same-ring cooldown refusal.
const REFUSED_BURST: &[u8] = &[8, 8, 16, 1, 24, 41, 34, 8, 8, 1, 16, 1, 42, 2, 8, 9];
const COMMITTED_RING: &[u8] = &[8, 8, 16, 1, 24, 42, 34, 8, 8, 2, 16, 1, 42, 2, 8, 1];
const REFUSED_COOLDOWN: &[u8] = &[8, 8, 16, 1, 24, 44, 34, 8, 8, 3, 16, 1, 42, 2, 8, 9];
const CAPS: &[u32] = &[4, 6, 12, 14, 179];

#[test]
fn hotkey_replies_clear_pending_in_order_and_only_inventory_delta_equips_ring() -> Result<(), Error>
{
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
    let backpack = item(1, 2854)?;
    let ring = item(2, 3004)?;
    let necklace = item(3, 3056)?;
    let initial = CharacterInventory {
        main_backpack: Some(backpack),
        entries: vec![ring, necklace],
        equipment: vec![],
    };
    let committed = CharacterInventory {
        main_backpack: Some(backpack),
        entries: vec![necklace],
        equipment: vec![EquippedItem {
            slot: EquipmentSlot::Ring,
            item: ring,
        }],
    };
    let (client, mut peer) = tokio::io::duplex(64 * 1024);
    let (session, handshake) = tokio::join!(
        Session::admit(
            client,
            Admission {
                appearance_items: None,
                schema_revision: 1,
                character_id: wire::CharacterId::decode(&id(4))?,
                admission_material: b"i17d",
                client_build_id: "hotkey-replay",
                supported_capabilities: CAPS,
                deadline: Duration::from_secs(5),
            }
        ),
        admit_peer(&mut peer, &initial)
    );
    handshake?;
    let (link, commands, outbox) = play_channel();
    let driver = tokio::spawn(run_session(session?, commands, outbox));
    while !link.hotkey_equip_panel().selected || link.hotkey_equip_panel().items.len() < 2 {
        tokio::task::yield_now().await;
    }
    assert!(link.hotkey_equip_assign(0, 3056));
    assert!(link.hotkey_equip_assign(1, 3004));

    for (command_id, key, definition, reply, outcome) in [
        (1, 58, 3056u32, REFUSED_BURST, ItemMoveOutcome::Rejected),
        (2, 59, 3004, COMMITTED_RING, ItemMoveOutcome::Moved),
        (3, 59, 3004, REFUSED_COOLDOWN, ItemMoveOutcome::Rejected),
    ] {
        let press = NormalizedInputEvent::Key {
            code: KeyCode::new(key)?,
            state: ButtonState::Pressed,
            modifiers: Modifiers::NONE,
            repeat: false,
        };
        assert!(link.hotkey_equip_input(std::slice::from_ref(&press)));
        assert!(link.hotkey_equip_panel().pending);
        assert!(link.hotkey_equip_input(&[press]));
        let frame = read_frame(&mut peer).await?;
        let command = wire::decode_wire_envelope(&frame)?.client_command(1)?;
        assert_eq!(
            (command.command_id, command.command_type),
            (command_id, 348)
        );
        assert_eq!(command.payload, definition.to_be_bytes());

        let expected_inventory = if command_id == 3 {
            &committed
        } else {
            &initial
        };
        assert_eq!(
            link.inventory_panel().inventory.as_ref(),
            Some(expected_inventory)
        );
        write_frame(&mut peer, reply).await?;
        while link.hotkey_equip_panel().pending {
            tokio::task::yield_now().await;
        }
        assert_eq!(link.hotkey_equip_panel().outcome, Some(outcome));
        assert_eq!(
            link.inventory_panel().inventory.as_ref(),
            Some(expected_inventory)
        );
        if command_id == 2 {
            let inventory = inventory_payload(&committed)?;
            write_frame(
                &mut peer,
                &wire::encode_state_delta(
                    1,
                    43,
                    wire::item_view::STATE_DOMAIN_CHARACTER_INVENTORY,
                    1,
                    2,
                    wire::item_view::DELTA_TYPE_CHARACTER_INVENTORY_V1,
                    &inventory,
                )?,
            )
            .await?;
        }
        let expected_inventory = if command_id == 1 {
            &initial
        } else {
            &committed
        };
        while link.inventory_panel().inventory.as_ref() != Some(expected_inventory) {
            tokio::task::yield_now().await;
        }
    }
    drop(peer);
    driver.await?;
    Ok(())
}

async fn admit_peer(peer: &mut DuplexStream, inventory: &CharacterInventory) -> Result<(), Error> {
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
    use wire::world_spatial_entities as entities;
    let position = wire::world_spatial::ActorPosition {
        x: 100,
        y: 200,
        floor: 0,
    };
    let spatial = entities::encode_world_spatial_entities_snapshot_with_item_handles(
        &entities::WorldSpatialEntitiesSnapshot {
            content_generation: [0x11; 32],
            actor_position: position,
            own_identity: id(4),
            entities: vec![entities::WorldSpatialEntity {
                motion: None,
                display_name: None,
                kind: entities::EntityKind::Player,
                entity: entities::EntityRef {
                    identity: id(4),
                    generation: 1,
                },
                position,
                detail: entities::EntityDetail::Actor {
                    direction: wire::world_spatial::StepDirection::South,
                    appearance_ref: 1,
                    health_percent: 100,
                },
            }],
        },
    )
    .map_err(|error| format!("{error:?}"))?;
    let overlay = wire::world_object::encode_world_object_overlay_snapshot(&[])
        .map_err(|error| format!("{error:?}"))?;
    let inventory = inventory_payload(inventory)?;
    for frame in wire::encode_single_chunk_snapshot(
        1,
        1,
        40,
        &[
            wire::DomainSnapshot {
                domain_id: 1,
                revision: 1,
                snapshot_type: entities::SNAPSHOT_TYPE_WORLD_SPATIAL_ENTITIES_V2,
                payload: &spatial,
            },
            wire::DomainSnapshot {
                domain_id: 2,
                revision: 1,
                snapshot_type: 1,
                payload: &overlay,
            },
            wire::DomainSnapshot {
                domain_id: wire::item_view::STATE_DOMAIN_CHARACTER_INVENTORY,
                revision: 1,
                snapshot_type: 1,
                payload: &inventory,
            },
            wire::DomainSnapshot {
                domain_id: 14,
                revision: 1,
                snapshot_type: 1,
                payload: &[],
            },
        ],
    )? {
        write_frame(peer, &frame).await?;
    }
    Ok(())
}

fn id(marker: u8) -> [u8; 16] {
    let mut id = [marker; 16];
    id[6] = 0x70;
    id[8] = 0x80;
    id
}

fn item(handle: u64, definition: u32) -> Result<ItemEntry, Error> {
    Ok(ItemEntry {
        appearance_id: 0,
        handle: handle.try_into()?,
        item_definition_ref: definition.try_into()?,
        count: 1u32.try_into()?,
        sub_type: 0,
    })
}

fn inventory_payload(inventory: &CharacterInventory) -> Result<Vec<u8>, Error> {
    wire::item_view::encode_character_inventory_with_equip_drop(inventory, true)
        .map_err(|error| format!("{error:?}").into())
}
