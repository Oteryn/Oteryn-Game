use oteryn_client::play::{PlayView, Pushed};
use oteryn_renderer::TileCoord;
use oteryn_session::test_support::wire;
use oteryn_session::{Admission, Session, SessionEvent, write_frame};
use std::time::Duration;
use wire::world_spatial::StepDirection;
use wire::world_spatial_entities::{
    EntityDetail, EntityFields, EntityKind, EntityLight, EntityLights, EntityRef,
    WorldSpatialEntitiesDelta, WorldSpatialEntitiesSnapshot, WorldSpatialEntity,
    encode_world_spatial_entities_delta_with_fields,
    encode_world_spatial_entities_snapshot_with_fields,
};

type TestResult = Result<(), Box<dyn std::error::Error + Send + Sync>>;

#[test]
fn f_w20b_native_scene_draws_strong_light_then_decay_fallback_and_expiry() -> TestResult {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?
                .block_on(replay())
        })?
        .join()
        .map_err(|_| "native light scenario panicked")?
}

async fn replay() -> TestResult {
    let mut own = [1; 16];
    own[6] = 0x70;
    own[8] = 0x80;
    let mut other = own;
    other[15] = 2;
    let caps = [6, 19];
    let fields = EntityFields::selected(&caps);
    let position = wire::world_spatial::ActorPosition {
        x: 0,
        y: 0,
        floor: 7,
    };
    let actor = |identity| WorldSpatialEntity {
        entity: EntityRef {
            identity,
            generation: 1,
        },
        kind: EntityKind::Player,
        position,
        detail: EntityDetail::Actor {
            direction: StepDirection::South,
            appearance_ref: 0,
            health_percent: 100,
        },
        motion: None,
        display_name: None,
    };
    let snapshot = encode_world_spatial_entities_snapshot_with_fields(
        &WorldSpatialEntitiesSnapshot {
            content_generation: [1; 32],
            actor_position: position,
            own_identity: own,
            entities: vec![actor(own), actor(other)],
        },
        fields,
        &EntityLights::new(),
    )
    .map_err(|error| format!("{error:?}"))?;
    let objects = wire::world_object::encode_world_object_overlay_snapshot(&[])
        .map_err(|error| format!("{error:?}"))?;
    let clock = wire::world_clock::encode_world_clock(wire::world_clock::WorldClock {
        tibian_minute: 0,
        light_level: 0,
        light_color: 215,
    })
    .map_err(|error| format!("{error:?}"))?;
    let (client, mut peer) = tokio::io::duplex(64 * 1024);
    write_frame(
        &mut peer,
        &wire::encode_server_accepted(&wire::ServerAcceptedValue {
            game_session_id: wire::GameSessionId::decode(&own)?,
            world_id: wire::WorldId::decode(&own)?,
            channel_id: wire::ChannelId::decode(&own)?,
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
        0,
        &[
            wire::DomainSnapshot {
                domain_id: 1,
                revision: 1,
                snapshot_type: 2,
                payload: &snapshot,
            },
            wire::DomainSnapshot {
                domain_id: 2,
                revision: 1,
                snapshot_type: 1,
                payload: &objects,
            },
            wire::DomainSnapshot {
                domain_id: 18,
                revision: 1,
                snapshot_type: 1,
                payload: &clock,
            },
        ],
    )? {
        write_frame(&mut peer, &frame).await?;
    }
    let deadline = Duration::from_secs(5);
    let mut session = Session::admit(
        client,
        Admission {
            appearance_items: None,
            schema_revision: 1,
            character_id: wire::CharacterId::decode(&own)?,
            admission_material: b"w20b-native-light",
            client_build_id: "oteryn-client/test",
            supported_capabilities: &caps,
            deadline,
        },
    )
    .await?;
    let mut view = PlayView::new(TileCoord::new(0, 0), 7, &[])?;
    let clock = session
        .admission_snapshot(wire::world_clock::STATE_DOMAIN_WORLD_CLOCK)
        .ok_or("world clock snapshot")?;
    view.apply_pushed(&Pushed {
        world_clock: Some(
            wire::world_clock::decode_world_clock(&clock.payload)
                .map_err(|error| format!("{error:?}"))?,
        ),
        ..Pushed::default()
    })?;

    // The wire carries the winning source only. Switch tint on fallback so the
    // scene must update color as well as radius for the existing actor.
    for (sequence, light, expected) in [
        (1, Some((6, 180)), Some((6.0, [255, 0, 0]))),
        (2, Some((8, 215)), Some((8.0, [255; 3]))),
        (3, Some((7, 215)), Some((7.0, [255; 3]))),
        (4, Some((3, 180)), Some((3.0, [255, 0, 0]))),
        (5, None, None),
    ] {
        let lights = light
            .map(|(level, color)| EntityLights::from([(other, EntityLight { level, color })]))
            .unwrap_or_default();
        let payload = encode_world_spatial_entities_delta_with_fields(
            &WorldSpatialEntitiesDelta {
                content_generation: [1; 32],
                actor_position: position,
                enter: vec![],
                update: vec![actor(other)],
                leave: vec![],
            },
            fields,
            &lights,
        )
        .map_err(|error| format!("{error:?}"))?;
        let frame = wire::encode_state_delta(1, sequence, 1, sequence, sequence + 1, 2, &payload)?;
        write_frame(&mut peer, &frame).await?;
        let events = session.wait_for_events(deadline).await?;
        assert!(events.iter().any(|event| matches!(
            event, SessionEvent::WorldSpatialEntities(delta) if delta.server_sequence == sequence
        )));
        view.apply_pushed(&Pushed {
            appearances: Some(session.visible_appearances()),
            ..Pushed::default()
        })?;
        let scene = view.scene();
        let lighting = &scene.sprites().lighting;
        let sources = &lighting.sources;
        assert_eq!(
            sources.len(),
            usize::from(expected.is_some()),
            "update {sequence}"
        );
        if let Some((level, color)) = expected {
            assert_eq!(
                sources[0].radius,
                level * scene.view().tile_px() as f32,
                "update {sequence}"
            );
            assert_eq!(sources[0].color, color, "update {sequence}");
        }
        let [x, y] = scene
            .view()
            .tile_to_screen(TileCoord::new(position.x, position.y));
        let half_tile = scene.view().tile_px() as f32 / 2.0;
        let tint = expected.map_or([0.0; 3], |(level, color)| {
            // Each tile of radius adds one fifth of the peak, up to full strength.
            let strength = (level * 0.2).min(1.0);
            color.map(|value| f32::from(value) / 255.0 * strength)
        });
        assert_eq!(
            lighting.sample([x + half_tile, y + half_tile]),
            tint,
            "update {sequence}"
        );
    }
    Ok(())
}
