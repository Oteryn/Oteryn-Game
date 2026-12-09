use oteryn_client::{input::StepDir, map::World, scene::Scene};
use oteryn_protocol_oteryn as wire;
use oteryn_session::{Admission, Session, SessionEvent, read_frame, write_frame};
use std::{sync::Arc, time::Duration};
use wire::world_spatial::ActorPosition;
use wire::world_spatial_entities::{
    DELTA_TYPE_WORLD_SPATIAL_ENTITIES_V2, EntityDetail, EntityFields, EntityKind, EntityLights,
    EntityRef, SNAPSHOT_TYPE_WORLD_SPATIAL_ENTITIES_V2, WorldSpatialEntitiesDelta,
    WorldSpatialEntitiesSnapshot, WorldSpatialEntity,
    encode_world_spatial_entities_delta_with_fields,
    encode_world_spatial_entities_snapshot_with_fields,
};

type Error = Box<dyn std::error::Error + Send + Sync>;
const CAPS: &[u32] = &[6, 286];
const DEADLINE: Duration = Duration::from_secs(5);
const GENERATION: [u8; 32] = [0x11; 32];
const ORIGIN: ActorPosition = ActorPosition {
    x: 100,
    y: 200,
    floor: 0,
};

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
    let player = actor(1, ORIGIN, EntityKind::Player, "Fixture Hero")?;
    let mut npc = actor(
        2,
        ActorPosition { x: 101, ..ORIGIN },
        EntityKind::Npc,
        "Sam",
    )?;
    let rat = actor(
        3,
        ActorPosition { y: 201, ..ORIGIN },
        EntityKind::Creature,
        "Rat",
    )?;
    let fields = EntityFields::selected(CAPS);
    let lights = EntityLights::new();
    let initial = encode_world_spatial_entities_snapshot_with_fields(
        &WorldSpatialEntitiesSnapshot {
            content_generation: GENERATION,
            actor_position: ORIGIN,
            own_identity: player.entity.identity,
            entities: vec![player, npc, rat],
        },
        fields,
        &lights,
    )
    .map_err(|error| format!("{error:?}"))?;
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
                    payload: &initial,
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
        .find(|entry| entry.entity.entity == player.entity)
        .ok_or("joined player appearance")?;
    let despawned_sprite_count = presentation(std::slice::from_ref(player_only))?
        .sprites()
        .instances()
        .len();

    npc.display_name = Some(
        wire::entity_names::EntityDisplayName::new("Rashid")
            .map_err(|error| format!("{error:?}"))?,
    );
    for (revision, update, leave, names) in [
        (2, vec![npc], vec![], 3),
        (3, vec![], vec![npc.entity, rat.entity], 1),
    ] {
        let payload = encode_world_spatial_entities_delta_with_fields(
            &WorldSpatialEntitiesDelta {
                content_generation: GENERATION,
                actor_position: ORIGIN,
                enter: vec![],
                update,
                leave,
            },
            fields,
            &lights,
        )
        .map_err(|error| format!("{error:?}"))?;
        write_frame(
            &mut peer,
            &wire::encode_state_delta(
                1,
                revision,
                1,
                revision - 1,
                revision,
                DELTA_TYPE_WORLD_SPATIAL_ENTITIES_V2,
                &payload,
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
                    .find(|entry| entry.entity.entity == npc.entity)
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

fn actor(
    marker: u8,
    position: ActorPosition,
    kind: EntityKind,
    label: &str,
) -> Result<WorldSpatialEntity, Error> {
    Ok(WorldSpatialEntity {
        entity: EntityRef {
            identity: id(marker),
            generation: 1,
        },
        position,
        kind,
        motion: None,
        display_name: Some(
            wire::entity_names::EntityDisplayName::new(label)
                .map_err(|error| format!("{error:?}"))?,
        ),
        detail: EntityDetail::Actor {
            direction: wire::world_spatial::StepDirection::South,
            appearance_ref: 1,
            health_percent: 100,
        },
    })
}
