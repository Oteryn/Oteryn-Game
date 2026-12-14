use oteryn_client::play::{play_channel, run_session};
use oteryn_client_ui::mail::Intent;
use oteryn_protocol_oteryn::{
    self as wire, CommandStatus, MessageType, item_inscription as inscription, item_view, mail,
};
use oteryn_session::{Admission, Session, read_frame, write_frame};
use std::time::Duration;
use tokio::io::DuplexStream;

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error + Send + Sync>>;

#[test]
fn f_i04_native_editor_replays_wire_ack_and_rereads_saved_text() -> TestResult {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?
                .block_on(async {
                    tokio::time::timeout(Duration::from_secs(10), exercise()).await?
                })
        })?
        .join()
        .map_err(|_| "I04 native editor worker panicked")?
}

async fn exercise() -> TestResult {
    let (client, mut peer) = tokio::io::duplex(64 * 1024);
    let session = admit(client, &mut peer).await?;
    let (link, commands, outbox) = play_channel();
    let task = tokio::spawn(run_session(session, commands, outbox));
    while !link.mail_panel().selected || link.inventory_panel().inventory.is_none() {
        tokio::task::yield_now().await;
    }

    let original = 7.try_into()?;
    assert!(link.inventory_select(original));
    link.mail_write_item(original);
    let initial = read_command(
        &mut peer,
        1,
        inscription::COMMAND_TYPE_ITEM_INSCRIPTION_READ,
    )
    .await?;
    assert_eq!(
        inscription::Request::decode(&initial),
        Some(inscription::Request { item_handle: 7 })
    );
    reply(&mut peer, 2, 1, &inscription_text("Original text", true)?).await?;
    while link.mail_panel().pending {
        tokio::task::yield_now().await;
    }
    assert_eq!(link.mail_panel().fields[2], "Original text");

    let text = "Signed in the native editor: żółw 🐢";
    link.mail_edit(2, text.into());
    link.mail_request(Intent::Write);
    let captured_request = read_command(&mut peer, 2, 124).await?;
    let mail::MailIntent::WriteText {
        item_handle,
        text: saved,
    } = mail::decode_intent(&captured_request).map_err(|error| format!("{error:?}"))?
    else {
        return Err("expected write intent".into());
    };
    assert_eq!((item_handle, saved.as_str()), (7, text));
    assert!(link.mail_panel().pending);
    let captured_reply = wire::encode_command_result(
        1,
        3,
        2,
        CommandStatus::Accepted,
        &[mail::MailOutcome::TextWritten as u8],
    )?;
    write_frame(&mut peer, &captured_reply).await?;
    while link.mail_panel().pending {
        tokio::task::yield_now().await;
    }
    assert_eq!(link.mail_panel().feedback, "Item text saved");

    // Reopen the transformed item under its refreshed handle and read its saved text.
    let refreshed = 8.try_into()?;
    let delta = wire::encode_state_delta(
        1,
        4,
        item_view::STATE_DOMAIN_CHARACTER_INVENTORY,
        1,
        2,
        1,
        &inventory(8, 2)?,
    )?;
    write_frame(&mut peer, &delta).await?;
    while !link
        .inventory_panel()
        .inventory
        .as_ref()
        .is_some_and(|view| view.entries.iter().any(|entry| entry.handle == refreshed))
    {
        tokio::task::yield_now().await;
    }
    assert!(!link.inventory_select(original));
    assert!(link.inventory_select(refreshed));
    link.mail_write_item(refreshed);
    let request = read_command(
        &mut peer,
        3,
        inscription::COMMAND_TYPE_ITEM_INSCRIPTION_READ,
    )
    .await?;
    assert_eq!(
        inscription::Request::decode(&request),
        Some(inscription::Request { item_handle: 8 })
    );
    assert!(link.mail_panel().fields[2].is_empty());
    reply(&mut peer, 5, 3, &inscription_text(&saved, false)?).await?;
    while link.mail_panel().pending {
        tokio::task::yield_now().await;
    }
    let panel = link.mail_panel();
    assert_eq!(panel.fields[2], text);
    assert_eq!(panel.feedback, "This item cannot be written on");
    assert!(!panel.pending);
    drop(link);
    drop(peer);
    task.await?;
    Ok(())
}

async fn read_command(peer: &mut DuplexStream, id: u64, kind: u32) -> TestResult<Vec<u8>> {
    let capture = read_frame(peer).await?;
    let envelope = wire::decode_wire_envelope(&capture)?;
    envelope.validate(wire::Direction::ClientToServer, true)?;
    assert_eq!(envelope.message_type(), MessageType::ClientCommand);
    assert_eq!(envelope.connection_generation(), 1);
    let command = envelope.client_command(1)?;
    assert_eq!((command.command_id, command.command_type), (id, kind));
    Ok(command.payload.to_vec())
}

fn inscription_text(text: &str, writable: bool) -> TestResult<Vec<u8>> {
    inscription::LegacyReply {
        text: text.into(),
        max_length: 1023,
        writable,
    }
    .encode()
    .ok_or_else(|| "inscription fixture reply".into())
}

async fn reply(peer: &mut DuplexStream, sequence: u64, id: u64, payload: &[u8]) -> TestResult {
    let frame = wire::encode_command_result(1, sequence, id, CommandStatus::Accepted, payload)?;
    write_frame(peer, &frame).await?;
    Ok(())
}

fn inventory(handle: u64, definition: u32) -> TestResult<Vec<u8>> {
    let item = |handle: u64, definition: u32| -> TestResult<item_view::ItemEntry> {
        Ok(item_view::ItemEntry {
            handle: handle.try_into()?,
            item_definition_ref: definition.try_into()?,
            count: 1.try_into()?,
            appearance_id: 0,
            sub_type: 0,
        })
    };
    item_view::encode_character_inventory(&item_view::CharacterInventory {
        main_backpack: Some(item(1, 3)?),
        entries: vec![item(handle, definition)?],
        equipment: Vec::new(),
    })
    .map_err(|error| format!("{error:?}").into())
}

async fn admit(client: DuplexStream, peer: &mut DuplexStream) -> TestResult<Session<DuplexStream>> {
    use wire::world_spatial::{ActorPosition, StepDirection};
    use wire::world_spatial_entities::{
        self as entities, EntityDetail, EntityKind, EntityRef, WorldSpatialEntitiesSnapshot,
        WorldSpatialEntity,
    };

    let caps = &[4, 6, 115, 511];
    let drive = async {
        read_frame(peer).await?;
        let accepted = wire::encode_server_accepted(&wire::ServerAcceptedValue {
            game_session_id: wire::GameSessionId::decode(&id(1))?,
            world_id: wire::WorldId::decode(&id(2))?,
            channel_id: wire::ChannelId::decode(&id(3))?,
            connection_generation: 1,
            current_server_sequence: 0,
            next_command_id: 1,
            schema_revision: 1,
            selected_capabilities: caps,
        })?;
        write_frame(peer, &accepted).await?;
        let position = ActorPosition {
            x: 100,
            y: 200,
            floor: 0,
        };
        let actor = EntityRef {
            identity: id(5),
            generation: 1,
        };
        let spatial = entities::encode_world_spatial_entities_snapshot_with_item_handles(
            &WorldSpatialEntitiesSnapshot {
                content_generation: [0x11; 32],
                actor_position: position,
                own_identity: actor.identity,
                entities: vec![WorldSpatialEntity {
                    motion: None,
                    display_name: None,
                    kind: EntityKind::Player,
                    entity: actor,
                    position,
                    detail: EntityDetail::Actor {
                        direction: StepDirection::North,
                        appearance_ref: 1,
                        health_percent: 100,
                    },
                }],
            },
        )
        .map_err(|error| format!("{error:?}"))?;
        let overlay = wire::world_object::encode_world_object_overlay_snapshot(&[])
            .map_err(|error| format!("{error:?}"))?;
        for frame in wire::encode_single_chunk_snapshot(
            1,
            1,
            1,
            &[
                wire::DomainSnapshot {
                    domain_id: wire::world_spatial::STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY,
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
                    domain_id: item_view::STATE_DOMAIN_CHARACTER_INVENTORY,
                    revision: 1,
                    snapshot_type: 1,
                    payload: &inventory(7, 1)?,
                },
            ],
        )? {
            write_frame(peer, &frame).await?;
        }
        Ok::<_, Box<dyn std::error::Error + Send + Sync>>(())
    };
    let (driven, admitted) = tokio::join!(
        drive,
        Session::admit(
            client,
            Admission {
                appearance_items: None,
                schema_revision: 1,
                character_id: wire::CharacterId::decode(&id(4))?,
                admission_material: b"i04-native-editor",
                client_build_id: "i04-native-editor",
                supported_capabilities: caps,
                deadline: Duration::from_secs(5),
            }
        )
    );
    driven?;
    Ok(admitted?)
}

fn id(marker: u8) -> [u8; 16] {
    let mut id = [marker; 16];
    id[6] = 0x70;
    id[8] = 0x80;
    id
}
