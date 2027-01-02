//! Replay a targeted USE result and inventory delta through the native play session.
use oteryn_client::play::{play_channel, run_session};
use oteryn_input_actions::{ButtonState, KeyCode, Modifiers, NormalizedInputEvent};
use oteryn_protocol_oteryn as wire;
use oteryn_session::{Admission, CharacterInventory, ItemEntry, Session, read_frame, write_frame};
use std::time::Duration;
use wire::item_view::{
    DELTA_TYPE_CHARACTER_INVENTORY_V1, SNAPSHOT_TYPE_CHARACTER_INVENTORY_V1,
    STATE_DOMAIN_CHARACTER_INVENTORY, decode_character_inventory, encode_character_inventory,
};
use wire::world_object::{MapUseTarget, UseDisposition, UseIntent, UseTarget};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error + Send + Sync>>;

const CAPABILITIES: &[u32] = &[4, 6, 11, 15, 18];
const DEADLINE: Duration = Duration::from_secs(5);

struct Capture {
    snapshot: Vec<u8>,
    delta: Vec<u8>,
    reply: Vec<u8>,
    revision: u64,
    new_revision: u64,
    expected: String,
}

impl Capture {
    fn load() -> TestResult<Self> {
        if let Some(root) = std::env::var_os("E2E_ALL_CAPTURE_DIR") {
            let root = std::path::Path::new(&root);
            let revisions = std::fs::read_to_string(root.join("i12-revisions.txt"))?;
            let revisions = revisions
                .split_whitespace()
                .map(str::parse::<u64>)
                .collect::<Result<Vec<_>, _>>()?;
            let [revision, base, new_revision, _] = revisions.as_slice() else {
                return Err("invalid I12 capture revisions".into());
            };
            assert_eq!(revision, base);
            return Ok(Self {
                snapshot: std::fs::read(root.join("i12-snapshot.bin"))?,
                delta: std::fs::read(root.join("i12-inventory.bin"))?,
                reply: std::fs::read(root.join("i12-result.bin"))?,
                expected: std::fs::read_to_string(root.join("i12-expected.txt"))?,
                revision: *revision,
                new_revision: *new_revision,
            });
        }

        // Local playback uses the same payload shapes and stable source IDs as the capture.
        let bag = item(1, 2854)?;
        let pick = item(2, 3456)?;
        let stone = item(3, 10310)?;
        let gold = item(4, 3031)?;
        let inventory = |entries| CharacterInventory {
            main_backpack: Some(bag),
            entries,
            ..Default::default()
        };
        Ok(Self {
            snapshot: encode_character_inventory(&inventory(vec![pick, stone])).map_err(debug)?,
            delta: encode_character_inventory(&inventory(vec![pick, gold])).map_err(debug)?,
            reply: wire::world_object::encode_use_result(UseDisposition::Committed)
                .map_err(debug)?,
            expected: "3456 1\n3031 1\n".into(),
            revision: 3,
            new_revision: 4,
        })
    }
}

fn debug(error: impl std::fmt::Debug) -> String {
    format!("{error:?}")
}

fn item(handle: u64, definition: u32) -> TestResult<ItemEntry> {
    Ok(ItemEntry {
        handle: handle.try_into()?,
        item_definition_ref: definition.try_into()?,
        count: 1.try_into()?,
        appearance_id: 0,
        sub_type: 0,
    })
}

fn id(seed: u8) -> [u8; 16] {
    let mut id = [seed; 16];
    id[6] = 0x70;
    id[8] = 0x80;
    id
}

#[test]
fn i12_targeted_result_clears_native_pending_and_shows_refined_item() -> TestResult {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?
                .block_on(async { tokio::time::timeout(DEADLINE, replay()).await? })
        })?
        .join()
        .map_err(|_| "native I12 replay panicked")?
}

async fn replay() -> TestResult {
    let capture = Capture::load()?;
    let before = decode_character_inventory(&capture.snapshot).map_err(debug)?;
    let after = decode_character_inventory(&capture.delta).map_err(debug)?;
    let retained: Vec<_> = before
        .entries
        .iter()
        .map(|entry| entry.handle)
        .filter(|handle| after.entries.iter().any(|entry| entry.handle == *handle))
        .collect();
    let [pick] = retained.as_slice() else {
        return Err("expected the retained pick in the capture".into());
    };
    let stone = before
        .entries
        .iter()
        .find(|entry| entry.handle != *pick)
        .ok_or("expected a shiny stone in the capture")?
        .handle;
    let refined = after
        .entries
        .iter()
        .find(|entry| entry.handle != *pick)
        .ok_or("expected a refined item in the capture")?;
    assert_eq!(refined.count.get(), 1);
    assert_ne!(stone, refined.handle);
    assert_eq!(
        wire::world_object::decode_use_result(&capture.reply).map_err(debug)?,
        UseDisposition::Committed
    );

    let (client, mut peer) = tokio::io::duplex(64 * 1024);
    let (session, served) = tokio::join!(
        Session::admit(
            client,
            Admission {
                appearance_items: None,
                schema_revision: 1,
                character_id: wire::CharacterId::decode(&id(4))?,
                admission_material: b"i12-replay",
                client_build_id: "native-i12-replay",
                supported_capabilities: CAPABILITIES,
                deadline: DEADLINE,
            },
        ),
        admit_peer(&mut peer, &capture),
    );
    served?;
    let (link, commands, outbox) = play_channel();
    let task = tokio::spawn(run_session(session?, commands, outbox));
    while !link.inventory_select(*pick) {
        tokio::task::yield_now().await;
    }
    assert!(link.inventory_use_with());
    assert!(link.use_with_armed());
    assert!(link.inventory_select(stone));
    assert!(link.inventory_use_with());
    let frame = read_frame(&mut peer).await?;
    let command = wire::decode_wire_envelope(&frame)?.client_command(1)?;
    assert_eq!(command.command_type, 2);
    assert_eq!(
        wire::world_object::decode_use_intent_target(CAPABILITIES, command.payload)
            .map_err(debug)?,
        UseIntent {
            target: UseTarget::Item(*pick),
            use_with: None,
            use_with_map_item: Some(MapUseTarget::Item(stone)),
            use_with_position: None,
        }
    );
    assert!(
        !link.use_with_armed(),
        "the sent use took the crosshair away"
    );
    assert!(link.inventory_select(*pick));
    assert!(
        link.inventory_use_with(),
        "the next use does not wait for the answer"
    );
    assert!(link.use_with_cancel_input(&[NormalizedInputEvent::Key {
        code: KeyCode::ESCAPE,
        state: ButtonState::Pressed,
        modifiers: Modifiers::NONE,
        repeat: false,
    }]));
    assert!(!link.use_with_armed());

    write_frame(
        &mut peer,
        &wire::encode_command_result(
            1,
            2,
            command.command_id,
            wire::CommandStatus::Accepted,
            &capture.reply,
        )?,
    )
    .await?;
    write_frame(
        &mut peer,
        &wire::encode_state_delta(
            1,
            3,
            STATE_DOMAIN_CHARACTER_INVENTORY,
            capture.revision,
            capture.new_revision,
            DELTA_TYPE_CHARACTER_INVENTORY_V1,
            &capture.delta,
        )?,
    )
    .await?;
    while !link.inventory_panel().rows().contains(refined) {
        tokio::task::yield_now().await;
    }
    let rows = link.inventory_panel().rows();
    let visible: String = rows
        .iter()
        .filter(|entry| Some(**entry) != after.main_backpack)
        .map(|entry| format!("{} {}\n", entry.item_definition_ref, entry.count))
        .collect();
    assert_eq!(visible, capture.expected);
    assert!(rows.iter().all(|entry| entry.handle != stone));
    assert_eq!(
        link.world_context_feedback().as_deref(),
        Some("Use with: completed")
    );
    assert!(link.inventory_select(*pick));
    assert!(
        link.inventory_use_with(),
        "the next use arms after the reply"
    );
    assert!(link.use_with_armed());
    drop(peer);
    task.await?;
    Ok(())
}

async fn admit_peer(peer: &mut tokio::io::DuplexStream, capture: &Capture) -> TestResult {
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
            selected_capabilities: CAPABILITIES,
        })?,
    )
    .await?;
    let position = wire::world_spatial::ActorPosition {
        x: 100,
        y: 200,
        floor: 0,
    };
    let generation = [0x11; 32];
    use wire::world_spatial_entities::{
        EntityDetail, EntityKind, EntityRef, WorldSpatialEntitiesSnapshot, WorldSpatialEntity,
        encode_world_spatial_entities_snapshot,
    };
    let spatial = encode_world_spatial_entities_snapshot(&WorldSpatialEntitiesSnapshot {
        content_generation: generation,
        actor_position: position,
        own_identity: id(5),
        entities: vec![WorldSpatialEntity {
            entity: EntityRef {
                identity: id(5),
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
    use wire::world_map::{MapViewHeader, WorldMapViewSnapshot, encode_world_map_snapshot};
    let map = encode_world_map_snapshot(&WorldMapViewSnapshot {
        header: MapViewHeader {
            content_generation: generation,
            bundle_digest: [0x22; 32],
            reset_epoch: 1,
            origin: position,
            first_visible_floor: 0,
        },
        tiles: vec![],
    })
    .map_err(debug)?;
    let container =
        wire::item_view::encode_open_container(&wire::item_view::OpenContainer::default())
            .map_err(debug)?;
    for frame in wire::encode_single_chunk_snapshot(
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
                domain_id: STATE_DOMAIN_CHARACTER_INVENTORY,
                revision: capture.revision,
                snapshot_type: SNAPSHOT_TYPE_CHARACTER_INVENTORY_V1,
                payload: &capture.snapshot,
            },
            wire::DomainSnapshot {
                domain_id: wire::item_view::STATE_DOMAIN_OPEN_CONTAINER,
                revision: 1,
                snapshot_type: wire::item_view::SNAPSHOT_TYPE_OPEN_CONTAINER_V1,
                payload: &container,
            },
            wire::DomainSnapshot {
                domain_id: wire::world_map::STATE_DOMAIN_WORLD_MAP_VIEW,
                revision: 1,
                snapshot_type: wire::world_map::SNAPSHOT_TYPE_WORLD_MAP_VIEW_SNAPSHOT_V1,
                payload: &map,
            },
        ],
    )? {
        write_frame(peer, &frame).await?;
    }
    Ok(())
}
