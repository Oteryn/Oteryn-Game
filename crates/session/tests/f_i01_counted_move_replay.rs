use oteryn_protocol_oteryn::{
    self as wire, CommandStatus, DomainSnapshot, ServerAcceptedValue,
    container_tree::{self, ContainerView, ContainerViews},
    inventory_capacity::InventoryCapacity,
    item_view::{self, CharacterInventory, ItemMoveSelection},
    world_spatial::{ActorPosition, StepDirection},
    world_spatial_entities::{
        self as entities, EntityDetail, EntityKind, EntityRef, WorldSpatialEntitiesSnapshot,
        WorldSpatialEntity,
    },
};
use oteryn_session::{
    Admission, CharacterId, ItemEntry, ItemMoveDestination, ItemMoveOutcome, Session, SessionEvent,
    item_movement::MoveRequest, read_frame, write_frame,
};
use std::time::Duration;
use tokio::io::DuplexStream;

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;
type VisibleView = (u8, usize, Vec<u32>);

const SELECTED: &[u32] = &[4, 6, 12, 14, 61, 508];
const GENERATION: [u8; 32] = [0x21; 32];
const POSITION: ActorPosition = ActorPosition {
    x: 100,
    y: 100,
    floor: 7,
};
const FREE: InventoryCapacity = InventoryCapacity {
    capacity: 40_000,
    free: 37_200,
};
const MOVED: &[u8] = &[0x08, 0x01];
// Generation-1 frames recorded from the protocol encoder for the scripted
// peer below. Keep the response bytes independent of the codecs under test.
const NESTED_DELTA: &[u8] = &[
    0x08, 0x09, 0x10, 0x01, 0x18, 0x29, 0x22, 0x39, 0x08, 0x0e, 0x10, 0x01, 0x18, 0x02, 0x20, 0x01,
    0x2a, 0x2f, 0x0a, 0x1a, 0x08, 0x01, 0x10, 0x0a, 0x18, 0x09, 0x20, 0x08, 0x2a, 0x07, 0x08, 0x0b,
    0x10, 0xa6, 0x16, 0x18, 0x01, 0x2a, 0x07, 0x08, 0x0c, 0x10, 0xd7, 0x17, 0x18, 0x1e, 0x0a, 0x11,
    0x08, 0x02, 0x10, 0x0b, 0x18, 0x0a, 0x20, 0x08, 0x2a, 0x07, 0x08, 0x0d, 0x10, 0xd7, 0x17, 0x18,
    0x64,
];
const CAPACITY_DELTA: &[u8] = &[
    0x08, 0x09, 0x10, 0x01, 0x18, 0x2a, 0x22, 0x40, 0x08, 0x01, 0x10, 0x05, 0x18, 0x06, 0x20, 0x02,
    0x2a, 0x36, 0x0a, 0x20, 0x21, 0x21, 0x21, 0x21, 0x21, 0x21, 0x21, 0x21, 0x21, 0x21, 0x21, 0x21,
    0x21, 0x21, 0x21, 0x21, 0x21, 0x21, 0x21, 0x21, 0x21, 0x21, 0x21, 0x21, 0x21, 0x21, 0x21, 0x21,
    0x21, 0x21, 0x21, 0x21, 0x12, 0x08, 0x08, 0xc8, 0x01, 0x10, 0xc8, 0x01, 0x18, 0x0e, 0x3a, 0x08,
    0x08, 0xc0, 0xb8, 0x02, 0x10, 0xd0, 0xa2, 0x02,
];
const MOVE_REPLY: &[u8] = &[
    0x08, 0x08, 0x10, 0x01, 0x18, 0x2b, 0x22, 0x08, 0x08, 0x07, 0x10, 0x01, 0x2a, 0x02, 0x08, 0x01,
];
const REPLAY_REPLY: &[u8] = &[
    0x08, 0x08, 0x10, 0x01, 0x18, 0x2c, 0x22, 0x08, 0x08, 0x07, 0x10, 0x03, 0x2a, 0x02, 0x08, 0x01,
];
const STALE_REPLY: &[u8] = &[
    0x08, 0x08, 0x10, 0x01, 0x18, 0x2d, 0x22, 0x08, 0x08, 0x08, 0x10, 0x01, 0x2a, 0x02, 0x08, 0x02,
];

#[test]
fn counted_move_reply_and_replay_publish_nested_counts_and_capacity_once() -> TestResult {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| scenario().map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "I01 replay scenario panicked")??;
    Ok(())
}

fn scenario() -> TestResult {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    runtime.block_on(async {
        let (client, mut server) = tokio::io::duplex(16 * 1024);
        tokio::time::timeout(Duration::from_secs(5), async {
            let peer = tokio::spawn(async move {
                play_wire(&mut server)
                    .await
                    .map_err(|error| error.to_string())
            });
            check_session(client).await?;
            peer.await??;
            Ok::<_, Box<dyn std::error::Error>>(())
        })
        .await??;
        Ok(())
    })
}

async fn check_session(client: DuplexStream) -> TestResult {
    let mut session = Session::admit(
        client,
        Admission {
            appearance_items: None,
            schema_revision: 1,
            character_id: CharacterId::decode(&uuid(4))?,
            admission_material: b"i01-replay",
            client_build_id: "i01-test",
            supported_capabilities: SELECTED,
            deadline: Duration::from_secs(2),
        },
    )
    .await?;
    let visible = |session: &Session<DuplexStream>| -> TestResult<Vec<VisibleView>> {
        Ok(session
            .container_views()
            .ok_or("nested views")?
            .views
            .iter()
            .map(|view| {
                (
                    view.view_id,
                    usize::from(view.capacity) - view.entries.len(),
                    view.entries.iter().map(|entry| entry.count.get()).collect(),
                )
            })
            .collect())
    };
    assert_eq!(visible(&session)?, [(1, 6, vec![1, 60]), (2, 7, vec![70])]);

    let request = MoveRequest {
        source: 12.try_into()?,
        destination: ItemMoveDestination::Container(11.try_into()?, None),
        count: Some(30),
    };
    let reply = session.move_item_counted(request).await?;
    assert_eq!(
        (reply.outcome, reply.detail),
        (ItemMoveOutcome::Moved, None)
    );
    assert_eq!(visible(&session)?, [(1, 6, vec![1, 30]), (2, 7, vec![100])]);
    let events = session.take_events();
    assert!(
        matches!(events.as_slice(), [SessionEvent::ContainerViews(views), SessionEvent::InventoryCapacity(capacity)]
        if views.server_sequence == 41 && views.base_revision == 1 && views.new_revision == 2
            && capacity.server_sequence == 42 && capacity.value == FREE)
    );
    assert_eq!(session.last_server_sequence(), 43);

    let stale = session
        .move_item_counted(MoveRequest {
            source: 99.try_into()?,
            ..request
        })
        .await?;
    assert_eq!(stale.outcome, ItemMoveOutcome::Stale);
    let replay = session.take_duplicate_outcomes();
    assert_eq!(replay.len(), 1);
    assert_eq!(
        (
            replay[0].command_id,
            replay[0].server_sequence,
            replay[0].status
        ),
        (7, 44, CommandStatus::DuplicateReplay)
    );
    assert_eq!(replay[0].payload, MOVED);
    assert!(session.take_events().is_empty());
    assert_eq!(visible(&session)?, [(1, 6, vec![1, 30]), (2, 7, vec![100])]);
    assert_eq!(session.last_server_sequence(), 45);
    Ok(())
}

async fn play_wire(server: &mut DuplexStream) -> TestResult {
    let bootstrap = read_frame(server).await?;
    assert_eq!(
        wire::decode_wire_envelope(&bootstrap)?
            .client_bootstrap()?
            .supported_capabilities,
        SELECTED
    );
    write_frame(
        server,
        &wire::encode_server_accepted(&ServerAcceptedValue {
            game_session_id: wire::GameSessionId::decode(&uuid(1))?,
            world_id: wire::WorldId::decode(&uuid(2))?,
            channel_id: wire::ChannelId::decode(&uuid(3))?,
            connection_generation: 1,
            current_server_sequence: 0,
            next_command_id: 7,
            schema_revision: 1,
            selected_capabilities: SELECTED,
        })?,
    )
    .await?;
    let own = [0xa0; 16];
    let spatial = entities::encode_world_spatial_entities_snapshot_with_item_handles(
        &WorldSpatialEntitiesSnapshot {
            content_generation: GENERATION,
            actor_position: POSITION,
            own_identity: own,
            entities: vec![WorldSpatialEntity {
                motion: None,
                display_name: None,
                kind: EntityKind::Player,
                entity: EntityRef {
                    identity: own,
                    generation: 1,
                },
                position: POSITION,
                detail: EntityDetail::Actor {
                    direction: StepDirection::South,
                    appearance_ref: 1,
                    health_percent: 100,
                },
            }],
        },
    )
    .map_err(debug)?;
    let overlay = wire::world_object::encode_world_object_overlay_snapshot(&[]).map_err(debug)?;
    let inventory = item_view::encode_character_inventory(&CharacterInventory {
        main_backpack: Some(entry(9, 2854, 1)?),
        entries: vec![entry(10, 2854, 1)?],
        equipment: vec![],
    })
    .map_err(debug)?;
    let initial = container_tree::encode_container_views(&views(60, 70)?).map_err(debug)?;
    for frame in wire::encode_single_chunk_snapshot(
        1,
        1,
        40,
        &[
            DomainSnapshot {
                domain_id: 1,
                revision: 5,
                snapshot_type: 2,
                payload: &spatial,
            },
            DomainSnapshot {
                domain_id: 2,
                revision: 1,
                snapshot_type: 1,
                payload: &overlay,
            },
            DomainSnapshot {
                domain_id: 9,
                revision: 1,
                snapshot_type: 1,
                payload: &inventory,
            },
            DomainSnapshot {
                domain_id: 14,
                revision: 1,
                snapshot_type: 1,
                payload: &initial,
            },
        ],
    )? {
        write_frame(server, &frame).await?;
    }
    expect_move(server, 7, 12).await?;
    for frame in [NESTED_DELTA, CAPACITY_DELTA, MOVE_REPLY] {
        write_frame(server, frame).await?;
    }
    expect_move(server, 8, 99).await?;
    for frame in [REPLAY_REPLY, STALE_REPLY] {
        write_frame(server, frame).await?;
    }
    Ok(())
}

async fn expect_move(server: &mut DuplexStream, id: u64, source: u64) -> TestResult {
    let bytes = read_frame(server).await?;
    let command = wire::decode_wire_envelope(&bytes)?.client_command(1)?;
    assert_eq!(
        (command.command_id, command.command_type),
        (id, item_view::COMMAND_TYPE_ITEM_MOVE_INTENT)
    );
    let (intent, count) = item_view::decode_item_move_intent_with_count_for(
        command.payload,
        ItemMoveSelection {
            equip_drop: true,
            container_tree: true,
            ..ItemMoveSelection::default()
        },
    )
    .map_err(debug)?;
    assert_eq!(intent.source.get(), source);
    assert_eq!(
        intent.destination,
        ItemMoveDestination::Container(11.try_into()?, None)
    );
    assert_eq!(count, Some(30));
    Ok(())
}

fn views(source: u32, target: u32) -> TestResult<ContainerViews> {
    Ok(ContainerViews {
        views: vec![
            ContainerView {
                view_id: 1,
                container_handle: 10.try_into()?,
                parent_handle: Some(9.try_into()?),
                capacity: 8,
                entries: vec![entry(11, 2854, 1)?, entry(12, 3031, source)?],
                browse: None,
            },
            ContainerView {
                view_id: 2,
                container_handle: 11.try_into()?,
                parent_handle: Some(10.try_into()?),
                capacity: 8,
                entries: vec![entry(13, 3031, target)?],
                browse: None,
            },
        ],
    })
}

fn entry(handle: u64, definition: u32, count: u32) -> TestResult<ItemEntry> {
    Ok(ItemEntry {
        appearance_id: 0,
        handle: handle.try_into()?,
        item_definition_ref: definition.try_into()?,
        count: count.try_into()?,
        sub_type: 0,
    })
}

fn uuid(seed: u8) -> [u8; 16] {
    [seed, 1, 2, 3, 4, 5, 0x70, 1, 0x80, 2, 3, 4, 5, 6, 7, seed]
}

fn debug(error: impl std::fmt::Debug) -> String {
    format!("{error:?}")
}
