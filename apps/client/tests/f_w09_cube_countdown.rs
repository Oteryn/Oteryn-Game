//! Replay the W09 command results and inventory replacements over a native session.
use oteryn_client::play::{FeatureForm, play_channel, run_session};
use oteryn_input_actions::{ButtonState, KeyCode, Modifier, Modifiers, NormalizedInputEvent};
use oteryn_protocol_oteryn as wire;
use oteryn_session::{Admission, Session, read_frame, write_frame};
use std::time::Duration;
use tokio::io::DuplexStream;
use wire::item_view::{
    CharacterInventory, DELTA_TYPE_CHARACTER_INVENTORY_V1, ItemEntry,
    SNAPSHOT_TYPE_CHARACTER_INVENTORY_V1, STATE_DOMAIN_CHARACTER_INVENTORY,
    encode_character_inventory,
};
use wire::potion_durations::{CAPABILITY_POTION_DURATIONS_V1, COMMAND_TYPE_POTION_DURATIONS_QUERY};
use wire::world_object::{COMMAND_TYPE_USE_INTENT, UseDisposition, encode_use_item_intent};

type Error = Box<dyn std::error::Error + Send + Sync>;
const CAPS: &[u32] = &[4, 6, 15, CAPABILITY_POTION_DURATIONS_V1];
const WAIT: Duration = Duration::from_secs(5);
// Fixed wire payload for one Wealth Duplex effect at the moment of activation.
const WEALTH_DURATION: &[u8] = &[1, 1, 119, 143, 0, 0, 0, 0, 128, 238, 54, 0, 0, 0, 0, 0];

#[test]
fn f_w09_cube_and_potion_wire_replay_updates_carried_items_and_countdown() -> Result<(), Error> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| -> Result<(), Error> {
            oteryn_client_runtime::ClientRuntime::new()?.block_on(async {
                let (client, server) = tokio::io::duplex(64 << 10);
                let backpack = item(1, 2854)?;
                let cube = item(2, 36827)?;
                let potion = item(3, 36727)?;
                let (release, observed) = tokio::sync::oneshot::channel();
                let peer = tokio::spawn(async move {
                    let mut server = server;
                    replay(&mut server, cube, potion).await?;
                    observed.await?;
                    Ok::<(), Error>(())
                });
                let mut session = Session::admit(
                    client,
                    Admission {
                        appearance_items: None,
                        schema_revision: 1,
                        character_id: wire::CharacterId::decode(&id(4))?,
                        admission_material: b"w09",
                        client_build_id: "w09-countdown-replay",
                        supported_capabilities: CAPS,
                        deadline: WAIT,
                    },
                )
                .await?;
                assert_eq!(
                    session.inventory().ok_or("joined inventory")?.entries,
                    [cube]
                );
                assert_eq!(
                    session.use_item(cube.handle).await?.disposition,
                    UseDisposition::Committed
                );
                assert_eq!(
                    session.use_item(potion.handle).await?.disposition,
                    UseDisposition::Committed
                );
                assert_eq!(
                    session.inventory().ok_or("reward inventory")?.entries,
                    [potion]
                );

                let (link, commands, outbox) = play_channel();
                let player = tokio::spawn(run_session(session, commands, outbox));
                let form = FeatureForm::all()
                    .iter()
                    .copied()
                    .find(|form| form.title(&link).starts_with("Potion durations"))
                    .ok_or("potion duration form")?;
                tokio::time::timeout(WAIT, async {
                    while link.feature_form_view(form).text.contains("unavailable") {
                        tokio::task::yield_now().await;
                    }
                })
                .await?;
                assert!(
                    link.potion_durations_input(&[NormalizedInputEvent::Key {
                        code: KeyCode::new(23)?,
                        state: ButtonState::Pressed,
                        modifiers: Modifiers::one(Modifier::Control)
                            .with(Modifier::Alt)
                            .with(Modifier::Shift),
                        repeat: false,
                    }])
                );
                let view = tokio::time::timeout(WAIT, async {
                    loop {
                        let view = link.feature_form_view(form);
                        if !view.pending && link.inventory_panel().rows() == [backpack] {
                            break view;
                        }
                        tokio::task::yield_now().await;
                    }
                })
                .await?;
                assert!(view.open);
                assert_eq!(view.text, "Wealth Duplex: 60:00\r\n");
                assert_eq!(link.inventory_panel().rows(), [backpack]);
                release
                    .send(())
                    .map_err(|_| "replay peer closed before observation")?;
                peer.await??;
                drop(link);
                tokio::time::timeout(WAIT, player).await??;
                Ok(())
            })?
        })?
        .join()
        .map_err(|_| "W09 client wire replay panicked")?
}

fn id(marker: u8) -> [u8; 16] {
    let mut bytes = [marker; 16];
    bytes[6] = 0x70;
    bytes[8] = 0x80;
    bytes
}

fn item(handle: u64, definition: u32) -> Result<ItemEntry, Error> {
    Ok(ItemEntry {
        appearance_id: 0,
        handle: handle.try_into()?,
        item_definition_ref: definition.try_into()?,
        count: 1.try_into()?,
        sub_type: 0,
    })
}

fn inventory(entries: Vec<ItemEntry>) -> Result<Vec<u8>, Error> {
    encode_character_inventory(&CharacterInventory {
        main_backpack: Some(item(1, 2854)?),
        entries,
        equipment: vec![],
    })
    .map_err(|error| format!("{error:?}").into())
}

async fn replay(peer: &mut DuplexStream, cube: ItemEntry, potion: ItemEntry) -> Result<(), Error> {
    use wire::world_spatial_entities::{
        EntityDetail, EntityKind, EntityRef, WorldSpatialEntitiesSnapshot, WorldSpatialEntity,
        encode_world_spatial_entities_snapshot_with_item_handles,
    };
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

    let position = wire::world_spatial::ActorPosition {
        x: 100,
        y: 200,
        floor: 0,
    };
    let spatial =
        encode_world_spatial_entities_snapshot_with_item_handles(&WorldSpatialEntitiesSnapshot {
            content_generation: [17; 32],
            actor_position: position,
            own_identity: id(4),
            entities: vec![WorldSpatialEntity {
                motion: None,
                display_name: None,
                kind: EntityKind::Player,
                entity: EntityRef {
                    identity: id(4),
                    generation: 1,
                },
                position,
                detail: EntityDetail::Actor {
                    direction: wire::world_spatial::StepDirection::South,
                    appearance_ref: 1,
                    health_percent: 100,
                },
            }],
        })
        .map_err(|error| format!("{error:?}"))?;
    let overlay = wire::world_object::encode_world_object_overlay_snapshot(&[])
        .map_err(|error| format!("{error:?}"))?;
    let frames = wire::encode_single_chunk_snapshot(
        1,
        1,
        1,
        &[
            wire::DomainSnapshot {
                domain_id: 1,
                revision: 1,
                snapshot_type: 2,
                payload: &spatial,
            },
            wire::DomainSnapshot {
                domain_id: 2,
                revision: 1,
                snapshot_type: 1,
                payload: &overlay,
            },
            wire::DomainSnapshot {
                domain_id: STATE_DOMAIN_CHARACTER_INVENTORY,
                revision: 1,
                snapshot_type: SNAPSHOT_TYPE_CHARACTER_INVENTORY_V1,
                payload: &inventory(vec![cube])?,
            },
        ],
    )?;
    let mut sequence = 0;
    for frame in frames {
        sequence = wire::decode_wire_envelope(&frame)?.server_sequence();
        write_frame(peer, &frame).await?;
    }

    for (command_id, source, remaining) in [(1, cube, vec![potion]), (2, potion, vec![])] {
        expect_command(
            peer,
            command_id,
            COMMAND_TYPE_USE_INTENT,
            &encode_use_item_intent(source.handle),
        )
        .await?;
        sequence += 1;
        write_frame(
            peer,
            &wire::encode_command_result(
                1,
                sequence,
                command_id,
                wire::CommandStatus::Accepted,
                &[8, 1],
            )?,
        )
        .await?;
        sequence += 1;
        write_frame(
            peer,
            &wire::encode_state_delta(
                1,
                sequence,
                STATE_DOMAIN_CHARACTER_INVENTORY,
                command_id,
                command_id + 1,
                DELTA_TYPE_CHARACTER_INVENTORY_V1,
                &inventory(remaining)?,
            )?,
        )
        .await?;
    }
    expect_command(peer, 3, COMMAND_TYPE_POTION_DURATIONS_QUERY, &[]).await?;
    write_frame(
        peer,
        &wire::encode_command_result(
            1,
            sequence + 1,
            3,
            wire::CommandStatus::Accepted,
            WEALTH_DURATION,
        )?,
    )
    .await?;
    Ok(())
}

async fn expect_command(
    peer: &mut DuplexStream,
    id: u64,
    kind: u32,
    payload: &[u8],
) -> Result<(), Error> {
    let bytes = read_frame(peer).await?;
    let envelope = wire::decode_wire_envelope(&bytes)?;
    let command = envelope.client_command(1)?;
    assert_eq!(
        (command.command_id, command.command_type, command.payload),
        (id, kind, payload)
    );
    Ok(())
}
