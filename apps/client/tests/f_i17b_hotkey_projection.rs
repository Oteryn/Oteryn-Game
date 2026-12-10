//! Replay a hotkey unequip exchange through the production Session and play loop.
use oteryn_client::play::{PlayLink, play_channel, run_session};
use oteryn_input_actions::{ButtonState, KeyCode, Modifiers, NormalizedInputEvent};
use oteryn_session::test_support::wire;
use oteryn_session::{Admission, CharacterId, ItemMoveOutcome, Session, read_frame, write_frame};
use std::time::Duration;
use tokio::io::{AsyncReadExt, DuplexStream};

type Error = Box<dyn std::error::Error + Send + Sync>;
const DEADLINE: Duration = Duration::from_secs(5);
const CAPABILITIES: &[u32] = &[4, 6, 12, 14, 179];
const TOGGLE: &[u8] = &[0, 0, 0, 21];
const MOVED: &[u8] = &[8, 1];

// Frozen v1 payloads. Handles 10, 11, and 12 name the main backpack, managed bag,
// and sword. The inventory delta keeps the bags and removes the right-hand entry.
// The container delta adds exactly that sword under managed bag 11.
const INVENTORY_AFTER: &[u8] = &[10, 6, 8, 10, 16, 20, 24, 1, 18, 6, 8, 11, 16, 20, 24, 1];
const INVENTORY_BEFORE: &[u8] = &[
    10, 6, 8, 10, 16, 20, 24, 1, 18, 6, 8, 11, 16, 20, 24, 1, 26, 10, 8, 4, 18, 6, 8, 12, 16, 21,
    24, 1,
];
const MANAGED_BEFORE: &[u8] = &[10, 6, 16, 11, 24, 10, 32, 20];
const MANAGED_AFTER: &[u8] = &[10, 14, 16, 11, 24, 10, 32, 20, 42, 6, 8, 12, 16, 21, 24, 1];

fn identity(last: u8) -> [u8; 16] {
    [
        1, 0x93, 0x4f, 0x10, 0x7c, 0, 0x70, 4, 0x80, 0x5b, 0x3b, 0x11, 0x22, 0x33, 0x44, last,
    ]
}

async fn peer(mut stream: DuplexStream) -> Result<(), Error> {
    read_frame(&mut stream).await?;
    write_frame(
        &mut stream,
        &wire::encode_server_accepted(&wire::ServerAcceptedValue {
            game_session_id: wire::GameSessionId::decode(&identity(1))?,
            world_id: wire::WorldId::decode(&identity(2))?,
            channel_id: wire::ChannelId::decode(&identity(3))?,
            connection_generation: 1,
            current_server_sequence: 0,
            next_command_id: 7,
            schema_revision: 1,
            selected_capabilities: CAPABILITIES,
        })?,
    )
    .await?;
    use wire::world_spatial::{ActorPosition, StepDirection};
    use wire::world_spatial_entities as entities;
    let position = ActorPosition {
        x: 7,
        y: 7,
        floor: 7,
    };
    let spatial = entities::encode_world_spatial_entities_snapshot_with_item_handles(
        &entities::WorldSpatialEntitiesSnapshot {
            content_generation: [7; 32],
            actor_position: position,
            own_identity: identity(4),
            entities: vec![entities::WorldSpatialEntity {
                display_name: None,
                motion: None,
                kind: entities::EntityKind::Player,
                entity: entities::EntityRef {
                    identity: identity(4),
                    generation: 1,
                },
                position,
                detail: entities::EntityDetail::Actor {
                    direction: StepDirection::South,
                    appearance_ref: 1,
                    health_percent: 100,
                },
            }],
        },
    )
    .map_err(|error| format!("spatial snapshot: {error:?}"))?;
    let overlay = wire::world_object::encode_world_object_overlay_snapshot(&[])
        .map_err(|error| format!("overlay: {error:?}"))?;
    let snapshots = [
        wire::DomainSnapshot {
            domain_id: wire::world_spatial::STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY,
            revision: 1,
            snapshot_type: entities::SNAPSHOT_TYPE_WORLD_SPATIAL_ENTITIES_V2,
            payload: &spatial,
        },
        wire::DomainSnapshot {
            domain_id: wire::world_object::STATE_DOMAIN_WORLD_OBJECT_OVERLAY,
            revision: 1,
            snapshot_type: wire::world_object::SNAPSHOT_TYPE_WORLD_OBJECT_OVERLAY_V1,
            payload: &overlay,
        },
        wire::DomainSnapshot {
            domain_id: 9,
            revision: 1,
            snapshot_type: 1,
            payload: INVENTORY_BEFORE,
        },
        wire::DomainSnapshot {
            domain_id: 11,
            revision: 1,
            snapshot_type: 1,
            payload: &[],
        },
        wire::DomainSnapshot {
            domain_id: 14,
            revision: 1,
            snapshot_type: 1,
            payload: MANAGED_BEFORE,
        },
    ];
    for frame in wire::encode_snapshot(1, 1, 40, &snapshots)? {
        write_frame(&mut stream, &frame).await?;
    }

    let command = read_frame(&mut stream).await?;
    let envelope = wire::decode_wire_envelope(&command)?;
    assert_eq!(envelope.connection_generation(), 1);
    let command = envelope.client_command(1)?;
    assert_eq!(
        (command.command_id, command.command_type, command.payload),
        (7, 348, TOGGLE)
    );

    for frame in [
        wire::encode_command_result(1, 41, 7, wire::CommandStatus::Accepted, MOVED)?,
        wire::encode_state_delta(1, 42, 9, 1, 2, 1, INVENTORY_AFTER)?,
        wire::encode_state_delta(1, 43, 14, 1, 2, 1, MANAGED_AFTER)?,
    ] {
        write_frame(&mut stream, &frame).await?;
    }
    let mut byte = [0];
    assert_eq!(stream.read(&mut byte).await?, 0);
    Ok(())
}

async fn until(mut condition: impl FnMut() -> bool) -> Result<(), Error> {
    tokio::time::timeout(DEADLINE, async {
        while !condition() {
            tokio::task::yield_now().await;
        }
    })
    .await?;
    Ok(())
}

fn right_hand(link: &PlayLink) -> Result<oteryn_client_ui::equipment::Slot, Error> {
    link.equipment_slots()
        .into_iter()
        .find(|slot| slot.label == "Right" && slot.available)
        .ok_or_else(|| "missing available right-hand slot".into())
}

#[test]
fn recorded_hotkey_toggle_clears_weapon_slot_and_adds_one_item_to_managed_bag() -> Result<(), Error>
{
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            let runtime = oteryn_client_runtime::ClientRuntime::new()?;
            runtime.block_on(async {
                let (client, server) = tokio::io::duplex(64 * 1024);
                let peer = tokio::spawn(peer(server));
                let session = Session::admit(
                    client,
                    Admission {
                        appearance_items: None,
                        schema_revision: 1,
                        character_id: CharacterId::decode(&identity(4))?,
                        admission_material: b"i17b-unequip-replay",
                        client_build_id: "i17b-test",
                        supported_capabilities: CAPABILITIES,
                        deadline: DEADLINE,
                    },
                )
                .await?;
                let (link, commands, outbox) = play_channel();
                let task = tokio::spawn(run_session(session, commands, outbox));
                until(|| {
                    link.hotkey_equip_panel().selected
                        && link.hotkey_equip_panel().items.contains(&21)
                        && link.container_panel().current().is_some()
                        && right_hand(&link).is_ok_and(|slot| slot.item.is_some())
                })
                .await?;
                let sword = right_hand(&link)?.item.ok_or("worn sword")?;
                assert_eq!(sword.item_definition_ref.get(), 21);
                assert!(link.container_panel().rows().is_empty());
                assert!(link.hotkey_equip_assign(0, sword.item_definition_ref.get()));
                assert!(link.hotkey_equip_input(&[NormalizedInputEvent::Key {
                    code: KeyCode::new(58)?,
                    state: ButtonState::Pressed,
                    modifiers: Modifiers::NONE,
                    repeat: false,
                }]));
                until(|| !link.container_panel().rows().is_empty()).await?;
                assert_eq!(
                    link.hotkey_equip_panel().outcome,
                    Some(ItemMoveOutcome::Moved)
                );
                assert_eq!(right_hand(&link)?.item, None);
                let target = link.container_panel();
                assert_eq!(
                    target
                        .current()
                        .ok_or("managed bag")?
                        .container_handle
                        .get(),
                    11
                );
                assert_eq!(target.rows(), &[sword]);

                drop(link);
                tokio::time::timeout(DEADLINE, task).await??;
                tokio::time::timeout(DEADLINE, peer).await???;
                Ok::<(), Error>(())
            })??;
            Ok::<(), Error>(())
        })?
        .join()
        .map_err(|_| "client replay thread panicked")?
}
