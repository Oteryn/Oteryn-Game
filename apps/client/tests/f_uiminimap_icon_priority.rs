use oteryn_client::play::{MinimapNavigation, PlayView, play_channel, run_session};
use oteryn_protocol_oteryn as wire;
use oteryn_session::{ActorPosition, Admission, Session, read_frame, write_frame};
use std::num::NonZeroU32;
use std::time::Duration;
use wire::item_view::{
    CharacterInventory, OpenContainer, encode_character_inventory, encode_open_container,
};
use wire::world_map::{
    MapDefinition, MapItem, MapOrigin, MapTile, MapViewHeader, WorldMapViewSnapshot,
};
use wire::world_spatial_entities::{
    EntityDetail, EntityKind, EntityRef, WorldSpatialEntitiesSnapshot, WorldSpatialEntity,
    encode_world_spatial_entities_snapshot,
};

type TestResult = Result<(), Box<dyn std::error::Error + Send + Sync>>;

const TEST_NAME: &str =
    "zoomed_minimap_click_uses_the_last_opaque_icon_and_preserves_palette_colors";
const WORLD: &str = "11111111-1111-7111-8111-111111111111";
const ORIGIN: ActorPosition = ActorPosition {
    x: 100,
    y: 200,
    floor: 7,
};

#[test]
fn zoomed_minimap_click_uses_the_last_opaque_icon_and_preserves_palette_colors() -> TestResult {
    if std::env::var_os("F_UIMINIMAP_PALETTE_CHILD").is_some() {
        return std::thread::Builder::new()
            .stack_size(64 << 20)
            .spawn(|| {
                tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()?
                    .block_on(check_projection())
            })?
            .join()
            .unwrap_or_else(|failure| std::panic::resume_unwind(failure));
    }
    let cache = tempfile::tempdir()?;
    let world = cache.path().join("Oteryn/minimap").join(WORLD);
    std::fs::create_dir_all(&world)?;
    let file = world.join(format!("{}-{}-1.json", "11".repeat(32), "22".repeat(32)));
    // TibiaWiki Automap, Legend lists grass #00CC00, road #999999 and water #3300CC.
    // https://tibia.fandom.com/wiki/Automap#Legend
    // Crystal 201189f8 src/lua/functions/core/game/lua_enums.cpp:1241,1245 exports
    // the red and green north markers. The native cache stores these marks in draw order.
    std::fs::write(
        file,
        serde_json::to_vec(&serde_json::json!({
            "version": 1,
            "cells": [[7, 96, 200, 24], [7, 100, 200, 129], [7, 104, 200, 40]],
            "markers": [
                {"floor": 7, "x": 101, "y": 200, "color": 14, "label": "Red north"},
                {"floor": 7, "x": 102, "y": 200, "color": 18, "label": "Green north"}
            ]
        }))?,
    )?;
    // Isolate the cache override from other tests and from the user's normal cache.
    let output = std::process::Command::new(std::env::current_exe()?)
        .env("LOCALAPPDATA", cache.path())
        .env_remove(oteryn_client::world::ASSET_DIR_ENV)
        .env("F_UIMINIMAP_PALETTE_CHILD", "1")
        .args(["--exact", TEST_NAME, "--nocapture"])
        .output()?;
    assert!(
        output.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    Ok(())
}

async fn check_projection() -> TestResult {
    let game_session_id = wire::GameSessionId::decode(&[
        0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x71, 0x11, 0x81, 0x11, 0x11, 0x11, 0x11, 0x11, 0x11,
        0x11,
    ])?;
    let (client, mut peer) = tokio::io::duplex(65536);
    let caps = [4, 6, 18, 64];
    let positions = [96, 100, 104].map(|x| ActorPosition { x, ..ORIGIN });
    let snapshot = WorldMapViewSnapshot {
        header: MapViewHeader {
            content_generation: [17; 32],
            bundle_digest: [34; 32],
            reset_epoch: 1,
            origin: ORIGIN,
            first_visible_floor: 7,
        },
        tiles: positions
            .into_iter()
            .map(|position| MapTile {
                position,
                items: vec![MapItem {
                    definition: MapDefinition::Item(NonZeroU32::MIN),
                    count: 1,
                    sub_type: 0,
                    origin: MapOrigin::DisplayOnly,
                    appearance_id: 0,
                }],
                more: false,
                ground_speed: 100,
            })
            .collect(),
    };
    let map = wire::world_map::encode_world_map_snapshot(&snapshot)
        .map_err(|error| format!("{error:?}"))?;
    let spatial = encode_world_spatial_entities_snapshot(&WorldSpatialEntitiesSnapshot {
        content_generation: [17; 32],
        actor_position: ORIGIN,
        own_identity: *game_session_id.as_bytes(),
        entities: vec![WorldSpatialEntity {
            entity: EntityRef {
                identity: *game_session_id.as_bytes(),
                generation: 1,
            },
            position: ORIGIN,
            kind: EntityKind::Player,
            motion: None,
            display_name: None,
            detail: EntityDetail::Actor {
                direction: wire::world_spatial::StepDirection::South,
                appearance_ref: 0,
                health_percent: 100,
            },
        }],
    })
    .map_err(|error| format!("spatial snapshot: {error:?}"))?;
    let inventory = encode_character_inventory(&CharacterInventory::default())
        .map_err(|error| format!("inventory snapshot: {error:?}"))?;
    let container = encode_open_container(&OpenContainer::default())
        .map_err(|error| format!("container snapshot: {error:?}"))?;
    let send_snapshot = async {
        let _ = read_frame(&mut peer).await?;
        write_frame(
            &mut peer,
            &wire::encode_server_accepted(&wire::ServerAcceptedValue {
                game_session_id,
                world_id: wire::WorldId::decode(game_session_id.as_bytes())?,
                channel_id: wire::ChannelId::decode(game_session_id.as_bytes())?,
                connection_generation: 1,
                current_server_sequence: 0,
                next_command_id: 1,
                schema_revision: 1,
                selected_capabilities: &caps,
            })?,
        )
        .await?;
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
                    domain_id: 9,
                    revision: 1,
                    snapshot_type: 1,
                    payload: &inventory,
                },
                wire::DomainSnapshot {
                    domain_id: 11,
                    revision: 1,
                    snapshot_type: 1,
                    payload: &container,
                },
                wire::DomainSnapshot {
                    domain_id: 17,
                    revision: 1,
                    snapshot_type: 1,
                    payload: &map,
                },
            ],
        )? {
            write_frame(&mut peer, &frame).await?;
        }
        Ok::<_, Box<dyn std::error::Error + Send + Sync>>(())
    };
    let (served, session) = tokio::join!(
        send_snapshot,
        Session::admit(
            client,
            Admission {
                appearance_items: None,
                schema_revision: 1,
                character_id: wire::CharacterId::decode(game_session_id.as_bytes())?,
                admission_material: b"minimap-fixture",
                client_build_id: "minimap-parity",
                supported_capabilities: &caps,
                deadline: Duration::from_secs(5),
            }
        )
    );
    served?;
    let session = session?;
    let mut view = PlayView::from_join(session.join_snapshot())?;
    view.bind_minimap_world(WORLD);
    view.set_live_map(&snapshot)?;
    view.navigate_minimap(MinimapNavigation::ZoomOut)?;
    view.navigate_minimap(MinimapNavigation::ZoomOut)?;
    let atlas = view.scene().atlas();
    let pixels_at = |position, size| {
        view.scene()
            .sprites()
            .instances()
            .iter()
            .filter(|q| q.position == position && q.size == size)
            .map(|q| {
                let x = (q.uv[0] * atlas.width() as f32) as usize;
                let y = (q.uv[1] * atlas.height() as f32) as usize;
                let offset = 4 * (y * atlas.width() as usize + x);
                atlas.rgba()[offset..offset + 4].to_vec()
            })
            .collect::<Vec<_>>()
    };
    // Four tiles share a cell of four pixels, so each tile is one pixel over the black cell.
    // The green north mark also covers the pixel of the water tile.
    for (x, colors) in [
        (56., vec![[0, 204, 0, 255]]),
        (60., vec![[153, 153, 153, 255]]),
        (64., vec![[51, 0, 204, 255], [0, 255, 0, 255]]),
    ] {
        assert_eq!(pixels_at([x, 48.], [4.; 2]), [[0, 0, 0, 255]]);
        assert_eq!(pixels_at([x, 48.], [1.; 2]), colors);
    }
    assert_eq!(
        pixels_at([63., 49.], [1.; 2]),
        [[255, 0, 0, 255], [0, 255, 0, 255]]
    );

    let (link, commands, outbox) = play_channel();
    let task = tokio::spawn(run_session(session, commands, outbox));
    tokio::time::timeout(Duration::from_secs(3), async {
        while !link.target_walk_state().selected {
            tokio::task::yield_now().await;
        }
    })
    .await?;
    view.navigate_minimap(MinimapNavigation::FloorUp)?;
    assert!(view.minimap_click(63.5, 49.5));
    view.tick(&link).map_err(|error| format!("{error:?}"))?;
    assert!(!link.target_walk_state().pending);
    view.navigate_minimap(MinimapNavigation::Centre)?;
    assert!(view.minimap_click(63.5, 49.5));
    view.tick(&link).map_err(|error| format!("{error:?}"))?;
    let frame = tokio::time::timeout(Duration::from_secs(3), read_frame(&mut peer)).await??;
    let command = wire::decode_wire_envelope(&frame)?.client_command(1)?;
    assert_eq!(
        command.command_type,
        wire::target_move::COMMAND_TYPE_TARGET_MOVE_INTENT
    );
    assert_eq!(
        wire::target_move::decode_target_move_intent(command.payload)
            .map_err(|error| format!("{error:?}"))?,
        wire::target_move::TargetMoveIntent::Walk(ActorPosition { x: 102, ..ORIGIN }),
    );
    drop(peer);
    tokio::time::timeout(Duration::from_secs(3), task).await??;
    Ok(())
}
