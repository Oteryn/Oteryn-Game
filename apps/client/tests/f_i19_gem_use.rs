//! A wire peer drives the real inventory USE_WITH input and play session.
use oteryn_client::play::{play_channel, run_session};
use oteryn_input_actions::{ButtonState, KeyCode, Modifier, Modifiers, NormalizedInputEvent};
use oteryn_protocol_oteryn::{
    self as wire,
    item_view::{self, CharacterInventory, ItemEntry},
    world_map,
    world_object::{self, UseDisposition},
    world_spatial::{self, ActorPosition, StepDirection},
    world_spatial_entities::{
        self as spatial, EntityDetail, EntityKind, EntityRef, WorldSpatialEntitiesSnapshot,
        WorldSpatialEntity,
    },
};
use oteryn_session::{Admission, Session, read_frame, write_frame};
use std::time::Duration;

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error + Send + Sync>>;
const CAPABILITIES: &[u32] = &[4, 6, 11, 15, 18];
const LIMIT: Duration = Duration::from_secs(10);

fn uuid(id: u8) -> [u8; 16] {
    [
        1, 0x93, 0x4f, 0x10, 0x7c, id, 0x70, 4, 0x80, 0x5b, 0x3b, 0x11, 0x22, 0x33, 0x44, id,
    ]
}

fn item(handle: u64, definition: u32, sub_type: u32) -> TestResult<ItemEntry> {
    Ok(ItemEntry {
        appearance_id: 0,
        handle: handle.try_into()?,
        item_definition_ref: definition.try_into()?,
        count: 1.try_into()?,
        sub_type,
    })
}

#[test]
fn gem_use_with_displays_the_transformed_weapon() -> TestResult {
    play_use(UseDisposition::Committed)
}

#[test]
fn refused_gem_use_with_keeps_both_original_items() -> TestResult {
    play_use(UseDisposition::StaleState)
}

fn play_use(disposition: UseDisposition) -> TestResult {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?
                .block_on(async { tokio::time::timeout(LIMIT, scenario(disposition)).await? })
        })?
        .join()
        .map_err(|_| "I19 client scenario panicked")?
}

#[allow(
    clippy::too_many_lines,
    reason = "the peer script and panel assertions share one recording"
)]
async fn scenario(disposition: UseDisposition) -> TestResult {
    let backpack = item(1, 2854, 0)?;
    let gem = item(2, 675, 0)?;
    let weapon = item(3, 3271, 0)?;
    let transformed = item(4, 679, 1000)?;
    let (client, mut server) = tokio::io::duplex(64 * 1024);
    let peer = tokio::spawn(async move {
        let bootstrap = read_frame(&mut server).await?;
        let bootstrap = wire::decode_wire_envelope(&bootstrap)?;
        assert_eq!(
            bootstrap.client_bootstrap()?.supported_capabilities,
            CAPABILITIES
        );
        write_frame(
            &mut server,
            &wire::encode_server_accepted(&wire::ServerAcceptedValue {
                game_session_id: wire::GameSessionId::decode(&uuid(1))?,
                world_id: wire::WorldId::decode(&uuid(2))?,
                channel_id: wire::ChannelId::decode(&uuid(3))?,
                connection_generation: 1,
                current_server_sequence: 0,
                next_command_id: 7,
                schema_revision: 1,
                selected_capabilities: CAPABILITIES,
            })?,
        )
        .await?;
        let origin = ActorPosition {
            x: 100,
            y: 200,
            floor: 0,
        };
        let own = EntityRef {
            identity: uuid(4),
            generation: 1,
        };
        let spatial = spatial::encode_world_spatial_entities_snapshot_with_item_handles(
            &WorldSpatialEntitiesSnapshot {
                content_generation: [6; 32],
                actor_position: origin,
                own_identity: own.identity,
                entities: vec![WorldSpatialEntity {
                    motion: None,
                    display_name: None,
                    kind: EntityKind::Player,
                    entity: own,
                    position: origin,
                    detail: EntityDetail::Actor {
                        direction: StepDirection::South,
                        appearance_ref: 1,
                        health_percent: 100,
                    },
                }],
            },
        )
        .map_err(|error| format!("{error:?}"))?;
        let map = world_map::encode_world_map_snapshot(&world_map::WorldMapViewSnapshot {
            header: world_map::MapViewHeader {
                content_generation: [6; 32],
                bundle_digest: [7; 32],
                reset_epoch: 0,
                origin,
                first_visible_floor: 0,
            },
            tiles: Vec::new(),
        })
        .map_err(|error| format!("{error:?}"))?;
        let inventory = |entries| {
            item_view::encode_character_inventory(&CharacterInventory {
                main_backpack: Some(backpack),
                entries,
                equipment: Vec::new(),
            })
            .map_err(|error| format!("{error:?}"))
        };
        let initial = inventory(vec![gem, weapon])?;
        for frame in wire::encode_snapshot(
            1,
            1,
            40,
            &[
                wire::DomainSnapshot {
                    domain_id: world_spatial::STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY,
                    revision: 1,
                    snapshot_type: spatial::SNAPSHOT_TYPE_WORLD_SPATIAL_ENTITIES_V2,
                    payload: &spatial,
                },
                wire::DomainSnapshot {
                    domain_id: world_map::STATE_DOMAIN_WORLD_MAP_VIEW,
                    revision: 1,
                    snapshot_type: world_map::SNAPSHOT_TYPE_WORLD_MAP_VIEW_SNAPSHOT_V1,
                    payload: &map,
                },
                wire::DomainSnapshot {
                    domain_id: item_view::STATE_DOMAIN_CHARACTER_INVENTORY,
                    revision: 1,
                    snapshot_type: item_view::SNAPSHOT_TYPE_CHARACTER_INVENTORY_V1,
                    payload: &initial,
                },
            ],
        )? {
            write_frame(&mut server, &frame).await?;
        }
        let command = read_frame(&mut server).await?;
        let command = wire::decode_wire_envelope(&command)?;
        assert_eq!(command.connection_generation(), 1);
        let command = command.client_command(1)?;
        assert_eq!(command.command_id, 7);
        assert_eq!(command.command_type, world_object::COMMAND_TYPE_USE_INTENT);
        // Recorded UseIntentV1 payload: item handle 2, use-with item handle 3.
        assert_eq!(command.payload, &[0x12, 2, 8, 2, 0x22, 4, 0x1a, 2, 8, 3]);
        let result = if disposition == UseDisposition::Committed {
            [8, 1]
        } else {
            [8, 4]
        };
        write_frame(
            &mut server,
            &wire::encode_command_result(1, 41, 7, wire::CommandStatus::Accepted, &result)?,
        )
        .await?;
        if disposition == UseDisposition::Committed {
            write_frame(
                &mut server,
                &wire::encode_state_delta(
                    1,
                    42,
                    item_view::STATE_DOMAIN_CHARACTER_INVENTORY,
                    1,
                    2,
                    item_view::DELTA_TYPE_CHARACTER_INVENTORY_V1,
                    &[
                        0x0a, 7, 8, 1, 16, 0xa6, 0x16, 24, 1, 0x12, 10, 8, 4, 16, 0xa7, 5, 24, 1,
                        32, 0xe8, 7,
                    ],
                )?,
            )
            .await?;
        }
        // Keep the transport open until after the caller observes inventory and feedback.
        let mut byte = [0];
        assert_eq!(
            tokio::io::AsyncReadExt::read(&mut server, &mut byte).await?,
            0
        );
        Ok::<_, Box<dyn std::error::Error + Send + Sync>>(())
    });

    let session = Session::admit(
        client,
        Admission {
            appearance_items: None,
            schema_revision: 1,
            character_id: wire::CharacterId::decode(&uuid(4))?,
            admission_material: b"i19-client-fixture",
            client_build_id: "i19-client-test",
            supported_capabilities: CAPABILITIES,
            deadline: LIMIT,
        },
    )
    .await?;
    let (link, commands, outbox) = play_channel();
    let task = tokio::spawn(run_session(session, commands, outbox));
    while link.inventory_panel().rows() != [backpack, gem, weapon] {
        tokio::task::yield_now().await;
    }
    assert!(link.inventory_input(&[NormalizedInputEvent::Key {
        code: KeyCode::new(12)?,
        state: ButtonState::Pressed,
        modifiers: Modifiers::one(Modifier::Control),
        repeat: false,
    }]));
    assert!(link.inventory_panel().open);
    assert!(link.inventory_select(gem.handle));
    assert!(link.inventory_use_with());
    assert!(link.inventory_select(weapon.handle));
    assert!(link.inventory_use_with());
    let (feedback, expected) = if disposition == UseDisposition::Committed {
        ("Use with: completed", vec![backpack, transformed])
    } else {
        ("Use with: target changed", vec![backpack, gem, weapon])
    };
    while link.world_context_feedback().as_deref() == Some("Use with: waiting for server") {
        tokio::task::yield_now().await;
    }
    assert_eq!(link.world_context_feedback().as_deref(), Some(feedback));
    assert!(!link.use_with_armed());
    if disposition == UseDisposition::Committed {
        while link.inventory_panel().rows().contains(&weapon) {
            tokio::task::yield_now().await;
        }
    }
    assert_eq!(link.inventory_panel().rows(), expected);
    if disposition == UseDisposition::Committed {
        assert!(link.inventory_select(transformed.handle));
        assert!(link.inventory_panel().text().contains("679 ×1"));
    }
    drop(link);
    task.await?;
    peer.await??;
    Ok(())
}
