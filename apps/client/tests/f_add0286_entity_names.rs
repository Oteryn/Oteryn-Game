use oteryn_client::{input::StepDir, map::World, scene::Scene};
use oteryn_protocol_oteryn as wire;
use oteryn_session::{Admission, Session, SessionEvent, read_frame, write_frame};
use std::{sync::Arc, time::Duration};
use wire::world_spatial::ActorPosition;
use wire::world_spatial_entities::{
    DELTA_TYPE_WORLD_SPATIAL_ENTITIES_V2, SNAPSHOT_TYPE_WORLD_SPATIAL_ENTITIES_V2,
};

type Error = Box<dyn std::error::Error + Send + Sync>;
const CAPS: &[u32] = &[6, 286];
const DEADLINE: Duration = Duration::from_secs(5);
const ORIGIN: ActorPosition = ActorPosition {
    x: 100,
    y: 200,
    floor: 0,
};

// Capability 286 payloads captured from the scripted peer with the native wire codec.
// Initial: Fixture Hero, Sam, Rat. Refresh: NPC 2 becomes Rashid. Despawn: NPC 2 and Rat 3.
const INITIAL: &[u8] = &[
    0x0a, 0x20, 0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x11,
    0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x11,
    0x11, 0x11, 0x12, 0x06, 0x08, 0xc8, 0x01, 0x10, 0x90, 0x03, 0x1a, 0x10, 0x01, 0x01, 0x01, 0x01,
    0x01, 0x01, 0x70, 0x01, 0x80, 0x01, 0x01, 0x01, 0x01, 0x01, 0x01, 0x01, 0x22, 0x32, 0x08, 0x01,
    0x12, 0x10, 0x01, 0x01, 0x01, 0x01, 0x01, 0x01, 0x70, 0x01, 0x80, 0x01, 0x01, 0x01, 0x01, 0x01,
    0x01, 0x01, 0x18, 0x01, 0x22, 0x06, 0x08, 0xc8, 0x01, 0x10, 0x90, 0x03, 0x28, 0x03, 0x30, 0x01,
    0x38, 0x64, 0x6a, 0x0c, 0x46, 0x69, 0x78, 0x74, 0x75, 0x72, 0x65, 0x20, 0x48, 0x65, 0x72, 0x6f,
    0x22, 0x29, 0x08, 0x05, 0x12, 0x10, 0x02, 0x02, 0x02, 0x02, 0x02, 0x02, 0x70, 0x02, 0x80, 0x02,
    0x02, 0x02, 0x02, 0x02, 0x02, 0x02, 0x18, 0x01, 0x22, 0x06, 0x08, 0xca, 0x01, 0x10, 0x90, 0x03,
    0x28, 0x03, 0x30, 0x01, 0x38, 0x64, 0x6a, 0x03, 0x53, 0x61, 0x6d, 0x22, 0x29, 0x08, 0x02, 0x12,
    0x10, 0x03, 0x03, 0x03, 0x03, 0x03, 0x03, 0x70, 0x03, 0x80, 0x03, 0x03, 0x03, 0x03, 0x03, 0x03,
    0x03, 0x18, 0x01, 0x22, 0x06, 0x08, 0xc8, 0x01, 0x10, 0x92, 0x03, 0x28, 0x03, 0x30, 0x01, 0x38,
    0x64, 0x6a, 0x03, 0x52, 0x61, 0x74,
];
const REFRESH: &[u8] = &[
    0x0a, 0x20, 0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x11,
    0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x11,
    0x11, 0x11, 0x12, 0x06, 0x08, 0xc8, 0x01, 0x10, 0x90, 0x03, 0x22, 0x2c, 0x08, 0x05, 0x12, 0x10,
    0x02, 0x02, 0x02, 0x02, 0x02, 0x02, 0x70, 0x02, 0x80, 0x02, 0x02, 0x02, 0x02, 0x02, 0x02, 0x02,
    0x18, 0x01, 0x22, 0x06, 0x08, 0xca, 0x01, 0x10, 0x90, 0x03, 0x28, 0x03, 0x30, 0x01, 0x38, 0x64,
    0x6a, 0x06, 0x52, 0x61, 0x73, 0x68, 0x69, 0x64,
];
const DESPAWN: &[u8] = &[
    0x0a, 0x20, 0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x11,
    0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x11,
    0x11, 0x11, 0x12, 0x06, 0x08, 0xc8, 0x01, 0x10, 0x90, 0x03, 0x2a, 0x14, 0x0a, 0x10, 0x02, 0x02,
    0x02, 0x02, 0x02, 0x02, 0x70, 0x02, 0x80, 0x02, 0x02, 0x02, 0x02, 0x02, 0x02, 0x02, 0x10, 0x01,
    0x2a, 0x14, 0x0a, 0x10, 0x03, 0x03, 0x03, 0x03, 0x03, 0x03, 0x70, 0x03, 0x80, 0x03, 0x03, 0x03,
    0x03, 0x03, 0x03, 0x03, 0x10, 0x01,
];

#[test]
fn native_name_glyphs_follow_initial_refresh_and_despawn_frames() -> Result<(), Error> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| -> Result<(), Error> {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?
                .block_on(replay_name_frames())
        })?
        .join()
        .map_err(|_| "ADD-0286 native name replay thread panicked")?
}

async fn replay_name_frames() -> Result<(), Error> {
    let (stream, mut peer) = tokio::io::duplex(64 * 1024);
    let overlay = wire::world_object::encode_world_object_overlay_snapshot(&[])
        .map_err(|error| format!("{error:?}"))?;
    let serving = async {
        read_frame(&mut peer).await?;
        write_frame(
            &mut peer,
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
        for frame in wire::encode_single_chunk_snapshot(
            1,
            1,
            1,
            &[
                wire::DomainSnapshot {
                    domain_id: 1,
                    revision: 1,
                    snapshot_type: SNAPSHOT_TYPE_WORLD_SPATIAL_ENTITIES_V2,
                    payload: INITIAL,
                },
                wire::DomainSnapshot {
                    domain_id: 2,
                    revision: 1,
                    snapshot_type: 1,
                    payload: &overlay,
                },
            ],
        )? {
            write_frame(&mut peer, &frame).await?;
        }
        Ok::<_, Error>(())
    };
    let (_, mut session) = tokio::try_join!(serving, async {
        Ok::<_, Error>(
            Session::admit(
                stream,
                Admission {
                    appearance_items: None,
                    schema_revision: 1,
                    character_id: wire::CharacterId::decode(&id(4))?,
                    admission_material: b"add-0286",
                    client_build_id: "add-0286-native-label-replay",
                    supported_capabilities: CAPS,
                    deadline: DEADLINE,
                },
            )
            .await?,
        )
    })?;

    let presentation = |entities: &[oteryn_session::VisibleAppearance]| -> Result<Scene, Error> {
        let mut scene = Scene::centered_on(
            Arc::new(World::builtin()?),
            None,
            oteryn_renderer::TileCoord::new(ORIGIN.x, ORIGIN.y),
            StepDir::South,
            &[],
        )?;
        scene.set_presentations(entities, ORIGIN.floor)?;
        Ok(scene)
    };
    let initial_entries = session.visible_appearances();
    let mut scene = presentation(&initial_entries)?;
    assert_eq!(scene.name_count(), 3);
    let initial_sprites = scene.sprites().instances().to_vec();
    let without_labels: Vec<_> = initial_entries
        .iter()
        .cloned()
        .map(|mut entry| {
            entry.entity.display_name = None;
            entry
        })
        .collect();
    assert!(initial_sprites.len() > presentation(&without_labels)?.sprites().instances().len());
    let player_only = initial_entries
        .iter()
        .find(|entry| entry.entity.entity.identity == id(1))
        .ok_or("joined player appearance")?;
    let despawned_sprite_count = presentation(std::slice::from_ref(player_only))?
        .sprites()
        .instances()
        .len();

    for (revision, payload, names) in [(2, REFRESH, 3), (3, DESPAWN, 1)] {
        write_frame(
            &mut peer,
            &wire::encode_state_delta(
                1,
                revision,
                1,
                revision - 1,
                revision,
                DELTA_TYPE_WORLD_SPATIAL_ENTITIES_V2,
                payload,
            )?,
        )
        .await?;
        assert!(
            session
                .wait_for_events(DEADLINE)
                .await?
                .iter()
                .any(|event| matches!(event, SessionEvent::WorldSpatialEntities(_)))
        );
        let appearances = session.visible_appearances();
        scene.set_presentations(&appearances, ORIGIN.floor)?;
        assert_eq!(scene.name_count(), names);
        if revision == 2 {
            assert_eq!(
                appearances
                    .iter()
                    .find(|entry| entry.entity.entity.identity == id(2))
                    .and_then(|entry| entry.entity.display_name)
                    .ok_or("refreshed NPC name")?
                    .as_str()
                    .map_err(|error| format!("{error:?}"))?,
                "Rashid"
            );
            assert_ne!(scene.sprites().instances(), initial_sprites);
        } else {
            assert_eq!(scene.sprites().instances().len(), despawned_sprite_count);
        }
    }
    Ok(())
}

fn id(marker: u8) -> [u8; 16] {
    let mut id = [marker; 16];
    id[6] = 0x70;
    id[8] = 0x80;
    id
}
