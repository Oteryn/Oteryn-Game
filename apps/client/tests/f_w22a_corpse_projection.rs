use oteryn_client::play::{PlayLink, play_channel, run_session};
use oteryn_protocol_oteryn as wire;
use oteryn_session::{Admission, Session, read_frame, write_frame};
use std::time::Duration;
use tokio::io::DuplexStream;
use wire::container_tree::{ContainerViewIntent, ContainerViewOutcome};

type Error = Box<dyn std::error::Error + Send + Sync>;
const CAPS: &[u32] = &[4, 6, 12, 14, 499];
const DEADLINE: Duration = Duration::from_secs(5);

// Domain 14 payloads for opening the corpse in view 0 and then replacing it with
// the bag view. The bag carries the charged amulet and filled vial. Field 5 is the icon.
const CORPSE: &[u8] =
    b"\x0a\x1a\x10\x2a\x20\x08\x2a\x09\x08\x2b\x10\x01\x18\x01\x28\xa6\x16\x2a\x09\x08\x2c\x10\x02\x18\x07\x28\xd7\x17";
const BAG: &[u8] =
    b"\x0a\x20\x10\x2b\x18\x2a\x20\x08\x2a\x0b\x08\x2d\x10\x03\x18\x01\x20\x05\x28\x89\x18\x2a\x0b\x08\x2e\x10\x04\x18\x01\x20\x01\x28\xba\x16";

#[test]
fn f_w22a_corpse_open_projects_nested_loot_icons_quantities_and_subtypes() -> Result<(), Error> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || -> Result<(), Error> {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?
                .block_on(async { tokio::time::timeout(DEADLINE, exercise()).await? })
        })?
        .join()
        .map_err(|_| "W22a client projection thread panicked")?
}

async fn exercise() -> Result<(), Error> {
    let (stream, mut peer) = tokio::io::duplex(64 * 1024);
    let (admission, session) = tokio::join!(
        admit_peer(&mut peer),
        Session::admit(
            stream,
            Admission {
                appearance_items: None,
                schema_revision: 1,
                character_id: wire::CharacterId::decode(&id(4))?,
                admission_material: b"w22a-client",
                client_build_id: "w22a-client",
                supported_capabilities: CAPS,
                deadline: DEADLINE,
            }
        )
    );
    admission?;
    let (link, commands, outbox) = play_channel();
    let task = tokio::spawn(run_session(session?, commands, outbox));
    while link.container_panel().views.is_none() {
        tokio::task::yield_now().await;
    }
    assert!(link.container_open(42.try_into()?));
    reply_to_open(&mut peer, 42, None, 1, CORPSE).await?;
    wait_for_view(&link, 42).await;
    assert_eq!(rows(&link), [(43, 2854, 1, 0), (44, 3031, 7, 0)]);

    assert!(link.container_open_nested(0, 42.try_into()?, 43.try_into()?, false));
    reply_to_open(&mut peer, 43, Some(0), 2, BAG).await?;
    wait_for_view(&link, 43).await;
    let panel = link.container_panel();
    assert_eq!(
        panel
            .current()
            .and_then(|view| view.parent_handle)
            .map(|h| h.get()),
        Some(42)
    );
    assert_eq!(rows(&link), [(45, 3081, 1, 5), (46, 2874, 1, 1)]);
    drop(link);
    task.await?;
    Ok(())
}

fn rows(link: &PlayLink) -> Vec<(u64, u16, u32, u32)> {
    link.container_panel()
        .rows()
        .iter()
        .map(|row| {
            (
                row.handle.get(),
                row.appearance_id,
                row.count.get(),
                row.sub_type,
            )
        })
        .collect()
}

async fn wait_for_view(link: &PlayLink, holder: u64) {
    loop {
        let panel = link.container_panel();
        if !panel.pending
            && panel
                .current()
                .is_some_and(|view| view.container_handle.get() == holder)
        {
            return;
        }
        tokio::task::yield_now().await;
    }
}

async fn reply_to_open(
    peer: &mut DuplexStream,
    handle: u64,
    replace_view: Option<u8>,
    revision: u64,
    payload: &[u8],
) -> Result<(), Error> {
    let frame = read_frame(peer).await?;
    let envelope = wire::decode_wire_envelope(&frame)?;
    let command = envelope.client_command(1)?;
    assert_eq!(
        command.command_type,
        wire::container_tree::COMMAND_TYPE_CONTAINER_VIEW_INTENT
    );
    assert_eq!(
        wire::container_tree::decode_container_view_intent(command.payload).map_err(debug)?,
        ContainerViewIntent::Open {
            handle: handle.try_into()?,
            replace_view
        },
    );
    write_frame(
        peer,
        &wire::encode_state_delta(1, 2 * revision, 14, revision, revision + 1, 1, payload)?,
    )
    .await?;
    write_frame(
        peer,
        &wire::encode_command_result(
            1,
            2 * revision + 1,
            command.command_id,
            wire::CommandStatus::Accepted,
            &wire::container_tree::encode_container_view_result(ContainerViewOutcome::Opened),
        )?,
    )
    .await?;
    Ok(())
}

async fn admit_peer(peer: &mut DuplexStream) -> Result<(), Error> {
    use wire::world_spatial::ActorPosition;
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
    let position = ActorPosition {
        x: 100,
        y: 101,
        floor: 0,
    };
    let own = id(5);
    let spatial =
        encode_world_spatial_entities_snapshot_with_item_handles(&WorldSpatialEntitiesSnapshot {
            content_generation: [0x11; 32],
            actor_position: position,
            own_identity: own,
            entities: vec![WorldSpatialEntity {
                entity: EntityRef {
                    identity: own,
                    generation: 1,
                },
                position,
                kind: EntityKind::Player,
                detail: EntityDetail::Actor {
                    direction: wire::world_spatial::StepDirection::South,
                    appearance_ref: 1,
                    health_percent: 100,
                },
                display_name: None,
                motion: None,
            }],
        })
        .map_err(debug)?;
    let overlay = wire::world_object::encode_world_object_overlay_snapshot(&[]).map_err(debug)?;
    let domains = [
        (1, 2, spatial.as_slice()),
        (2, 1, overlay.as_slice()),
        (9, 1, &[]),
        (11, 1, &[]),
        (14, 1, &[]),
    ]
    .map(|(domain_id, snapshot_type, payload)| wire::DomainSnapshot {
        domain_id,
        snapshot_type,
        payload,
        revision: 1,
    });
    for frame in wire::encode_single_chunk_snapshot(1, 1, 1, &domains)? {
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

fn debug(error: impl std::fmt::Debug) -> String {
    format!("{error:?}")
}
