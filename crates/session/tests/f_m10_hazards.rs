//! Replay the M10 presentation sequence over the real session transport.
use oteryn_protocol_oteryn::{
    ChannelId, DomainSnapshot, GameSessionId, ServerAcceptedValue, WorldId, encode_server_accepted,
    encode_single_chunk_snapshot, encode_state_delta,
};
use oteryn_protocol_oteryn::{actor_spell as vitals, appearance, world_object as overlay};
use oteryn_protocol_oteryn::{world_spatial as spatial, world_spatial_entities as entities};
use oteryn_session::{Admission, CharacterId, Session, SessionError, SessionEvent};
use oteryn_session::{read_frame, write_frame};
use std::time::Duration;

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

const CAPABILITIES: &[u32] = &[
    entities::CAPABILITY_WORLD_SPATIAL_ENTITIES,
    appearance::CAPABILITY_APPEARANCE_V1,
];

fn id(marker: u8) -> [u8; 16] {
    [
        0x01, 0x93, 0x4f, 0x10, 0x7c, 0, 0x70, marker, 0x80, 0x5b, 0x3b, 0x11, 0x22, 0x33, 0x44,
        marker,
    ]
}

#[test]
fn session_restores_dry_outfit_and_applies_hazard_updates_once() -> TestResult {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|error| error.to_string())?
                .block_on(replay())
                .map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "M10 client replay thread panicked")??;
    Ok(())
}

async fn replay() -> TestResult {
    let dictionary = appearance::Snapshot::decode(include_bytes!(
        "../../protocol-oteryn/tests/fixtures/appearance_snapshot_v1.bin"
    ))
    .map_err(|error| format!("appearance fixture: {error:?}"))?;
    let base = dictionary.bindings.first().ok_or("dry binding")?;
    let position = spatial::ActorPosition {
        x: 1,
        y: 2,
        floor: 7,
    };
    let generation = base.context.content_generation;
    let player = entities::WorldSpatialEntity {
        motion: None,
        display_name: None,
        kind: entities::EntityKind::Player,
        entity: base.entity,
        position,
        detail: entities::EntityDetail::Actor {
            direction: spatial::StepDirection::East,
            appearance_ref: base.appearance_ref,
            health_percent: 100,
        },
    };
    let mut trap = entities::WorldSpatialEntity {
        motion: None,
        display_name: None,
        kind: entities::EntityKind::GroundItem,
        entity: entities::EntityRef {
            identity: id(8),
            generation: 0,
        },
        position: spatial::ActorPosition { x: 2, ..position },
        detail: trap_detail(2145),
    };
    let initial = vitals::ActorVitals {
        health: 150,
        max_health: 150,
        mana: 55,
        max_mana: 55,
        ..vitals::ActorVitals::default()
    };
    let snapshot = encode_single_chunk_snapshot(
        1,
        1,
        40,
        &[
            DomainSnapshot {
                domain_id: spatial::STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY,
                revision: 1,
                snapshot_type: entities::SNAPSHOT_TYPE_WORLD_SPATIAL_ENTITIES_V2,
                payload: &entities::encode_world_spatial_entities_snapshot(
                    &entities::WorldSpatialEntitiesSnapshot {
                        content_generation: generation,
                        actor_position: position,
                        own_identity: player.entity.identity,
                        entities: vec![player, trap],
                    },
                )
                .map_err(|error| format!("spatial snapshot: {error:?}"))?,
            },
            DomainSnapshot {
                domain_id: overlay::STATE_DOMAIN_WORLD_OBJECT_OVERLAY,
                revision: 1,
                snapshot_type: overlay::SNAPSHOT_TYPE_WORLD_OBJECT_OVERLAY_V1,
                payload: &overlay::encode_world_object_overlay_snapshot(&[])
                    .map_err(|error| format!("overlay snapshot: {error:?}"))?,
            },
            DomainSnapshot {
                domain_id: vitals::STATE_DOMAIN_ACTOR_VITALS,
                revision: 1,
                snapshot_type: vitals::SNAPSHOT_TYPE_ACTOR_VITALS_V1,
                payload: &encode_vitals(initial)?,
            },
            DomainSnapshot {
                domain_id: appearance::STATE_DOMAIN_APPEARANCE,
                revision: 1,
                snapshot_type: appearance::SNAPSHOT_TYPE_APPEARANCE,
                payload: &dictionary
                    .encode()
                    .map_err(|error| format!("dictionary: {error:?}"))?,
            },
        ],
    )?;
    // Crystal 201189f8 data/scripts/movements/swimming.lua:1-3,20-37,46-53.
    let wet = appearance::Look::Outfit {
        look_type: 267,
        colours: [0; 4],
        addons: 0,
    };
    let outfit = |sequence, revision, look| -> TestResult<Vec<u8>> {
        let mappings = appearance::Mappings {
            context: base.context,
            upserts: vec![appearance::Binding {
                look,
                condition_revision: base.condition_revision + revision,
                owner_time_us: base.owner_time_us + revision,
                ..base.clone()
            }],
            forgets: vec![],
        }
        .encode()
        .map_err(|error| format!("outfit mapping: {error:?}"))?;
        Ok(encode_state_delta(
            1,
            sequence,
            appearance::STATE_DOMAIN_APPEARANCE,
            revision,
            revision + 1,
            appearance::DELTA_TYPE_APPEARANCE_MAPPINGS,
            &mappings,
        )?)
    };
    // Crystal 201189f8 data/scripts/movements/trap.lua:3,35.
    trap.detail = trap_detail(2146);
    let transformed =
        entities::encode_world_spatial_entities_delta(&entities::WorldSpatialEntitiesDelta {
            content_generation: generation,
            actor_position: position,
            enter: vec![],
            update: vec![trap],
            leave: vec![],
        })
        .map_err(|error| format!("trap transform: {error:?}"))?;
    let trap_frame = encode_state_delta(
        1,
        42,
        spatial::STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY,
        1,
        2,
        entities::DELTA_TYPE_WORLD_SPATIAL_ENTITIES_V2,
        &transformed,
    )?;
    let health = |sequence, revision, health| -> TestResult<Vec<u8>> {
        Ok(encode_state_delta(
            1,
            sequence,
            vitals::STATE_DOMAIN_ACTOR_VITALS,
            revision,
            revision + 1,
            vitals::DELTA_TYPE_ACTOR_VITALS_V1,
            &encode_vitals(vitals::ActorVitals { health, ..initial })?,
        )?)
    };
    // TibiaWiki Drowning (revision 854368) specifies 20 HP per tick.
    let drowning = health(44, 2, 110)?;
    let updates = [
        outfit(41, 1, wet.clone())?,
        trap_frame,
        health(43, 1, 130)?,
        drowning.clone(),
        outfit(45, 2, base.look.clone())?,
        drowning,
    ];
    let (client, mut server) = tokio::io::duplex(64 * 1024);
    let send = tokio::spawn(async move {
        read_frame(&mut server).await?;
        write_frame(
            &mut server,
            &encode_server_accepted(&ServerAcceptedValue {
                game_session_id: GameSessionId::decode(&id(1))?,
                world_id: WorldId::decode(&id(2))?,
                channel_id: ChannelId::decode(&id(3))?,
                connection_generation: 1,
                current_server_sequence: 40,
                next_command_id: 1,
                schema_revision: 1,
                selected_capabilities: CAPABILITIES,
            })?,
        )
        .await?;
        for frame in snapshot.iter().chain(&updates) {
            write_frame(&mut server, frame).await?;
        }
        Ok::<(), SessionError>(())
    });
    let receive = async {
        let mut session = Session::admit(
            client,
            Admission {
                appearance_items: None,
                schema_revision: 1,
                character_id: CharacterId::decode(&id(4))?,
                admission_material: b"m10-wire-replay",
                client_build_id: "m10-wire-replay",
                supported_capabilities: CAPABILITIES,
                deadline: Duration::from_secs(2),
            },
        )
        .await?;
        assert_eq!(session.actor_vitals(), Some(&initial));
        assert_eq!(
            session
                .visible_appearances()
                .iter()
                .find(|row| row.entity == player)
                .and_then(|row| row.look.as_ref()),
            Some(&base.look)
        );

        let duplicate = session.service_liveness(Duration::from_secs(2)).await;
        assert!(
            matches!(
                duplicate,
                Err(SessionError::ServerSequenceMismatch {
                    expected: 46,
                    actual: 44
                })
            ),
            "replayed drowning frame: {duplicate:?}"
        );
        assert_eq!(session.last_server_sequence(), 45);
        let events = session.take_events();
        let [
            SessionEvent::Appearance(wet_event),
            SessionEvent::WorldSpatialEntities(transform),
            SessionEvent::ActorVitals(field),
            SessionEvent::ActorVitals(drown),
            SessionEvent::Appearance(dry_event),
        ] = events.as_slice()
        else {
            return Err(format!("unexpected M10 client events: {events:?}").into());
        };
        for (event, look) in [(wet_event, &wet), (dry_event, &base.look)] {
            let oteryn_session::AppearanceUpdate::Mappings(mappings) = &event.value else {
                return Err("outfit update was not a mapping".into());
            };
            assert_eq!(
                mappings
                    .upserts
                    .as_slice()
                    .first()
                    .map(|binding| &binding.look),
                Some(look)
            );
        }
        assert_eq!(transform.value.update, [trap]);
        assert_eq!(
            session
                .world_entities()
                .and_then(|rows| rows.get(&trap.entity)),
            Some(&trap)
        );
        assert_eq!((field.value.health, drown.value.health), (130, 110));
        assert_eq!((field.new_revision, drown.new_revision), (2, 3));
        assert_eq!(
            session.actor_vitals(),
            Some(&vitals::ActorVitals {
                health: 110,
                ..initial
            })
        );
        assert_eq!(
            session
                .visible_appearances()
                .iter()
                .find(|row| row.entity == player)
                .and_then(|row| row.look.as_ref()),
            Some(&base.look)
        );
        Ok::<(), Box<dyn std::error::Error>>(())
    };
    let received = receive.await;
    send.await??;
    received
}

fn trap_detail(appearance: u32) -> entities::EntityDetail {
    entities::EntityDetail::Object {
        item_definition_ref: appearance,
        quantity: 1,
        item_handle: None,
    }
}

fn encode_vitals(value: vitals::ActorVitals) -> TestResult<Vec<u8>> {
    vitals::encode_actor_vitals(&value).map_err(|error| format!("vitals: {error:?}").into())
}
