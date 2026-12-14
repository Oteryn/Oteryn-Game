//! Encoded M10 wire sequence shared by the session and native play tests.
use oteryn_protocol_oteryn::{
    ChannelId, DomainSnapshot, GameSessionId, ServerAcceptedValue, WorldId, encode_server_accepted,
    encode_single_chunk_snapshot, encode_state_delta,
};
use oteryn_protocol_oteryn::{actor_spell as vitals, appearance, world_object as overlay};
use oteryn_protocol_oteryn::{world_spatial as spatial, world_spatial_entities as entities};
use oteryn_session::{Admission, CharacterId, Session, SessionError, read_frame, write_frame};
use std::time::Duration;
use tokio::io::DuplexStream;

pub type TestResult<T = ()> = Result<T, Box<dyn std::error::Error + Send + Sync>>;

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

pub struct Frames {
    pub snapshot: [Vec<u8>; 3],
    pub updates: [Vec<u8>; 6],
    pub initial: vitals::ActorVitals,
    pub player: entities::WorldSpatialEntity,
    pub trap: entities::WorldSpatialEntity,
    pub dry: appearance::Look,
    pub wet: appearance::Look,
}

pub fn frames() -> TestResult<Frames> {
    let dictionary = appearance::Snapshot::decode(include_bytes!(
        "../../../protocol-oteryn/tests/fixtures/appearance_snapshot_v1.bin"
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
    Ok(Frames {
        snapshot,
        updates,
        initial,
        player,
        trap,
        dry: base.look.clone(),
        wet,
    })
}

pub async fn admit(stream: DuplexStream) -> Result<Session<DuplexStream>, SessionError> {
    Session::admit(
        stream,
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
    .await
}

pub async fn send_snapshot(
    peer: &mut DuplexStream,
    snapshot: &[Vec<u8>],
) -> Result<(), SessionError> {
    read_frame(peer).await?;
    write_frame(
        peer,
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
    for frame in snapshot {
        write_frame(peer, frame).await?;
    }
    Ok(())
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
