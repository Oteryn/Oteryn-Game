use oteryn_protocol_oteryn::actor_spell::{self, SpellCastIntent};
use oteryn_protocol_oteryn::attack::{self, ActorCombatState, FightModes};
use oteryn_protocol_oteryn::world_object::{self, encode_world_object_overlay_snapshot};
use oteryn_protocol_oteryn::world_spatial::{self, ActorPosition};
use oteryn_protocol_oteryn::world_spatial_entities::{
    self, EntityRef, WorldSpatialEntitiesSnapshot,
};
use oteryn_protocol_oteryn::{
    ChannelId, DomainSnapshot, GameSessionId, ServerAcceptedValue, WorldId, decode_wire_envelope,
    encode_command_result, encode_server_accepted, encode_single_chunk_snapshot,
};
use oteryn_session::{
    Admission, CharacterId, CommandStatus, Session, SpellCastDisposition, read_frame, write_frame,
};
use std::time::Duration;
use tokio::io::DuplexStream;

type Error = Box<dyn std::error::Error + Send + Sync>;
type Peer = tokio::task::JoinHandle<Result<DuplexStream, Error>>;

use oteryn_session::spell_catalog::{
    CAPABILITY_ACTOR_SPELL_CATALOG_DIRECTION_V1, CAPABILITY_ACTOR_SPELL_CATALOG_V1,
    STATE_DOMAIN_ACTOR_SPELL_CATALOG,
};

fn id(marker: u8) -> [u8; 16] {
    [
        1, 0x93, 0x4f, 0x10, 0x7c, 0, 0x70, marker, 0x80, 0x5b, 0x3b, 0x11, 0x22, 0x33, 0x44,
        marker,
    ]
}

async fn peer(
    mut stream: DuplexStream,
    targeted: bool,
    expected: SpellCastIntent,
    catalog: Option<(Vec<u8>, bool)>,
    reply: (CommandStatus, Vec<u8>),
) -> Result<DuplexStream, Error> {
    let bootstrap = read_frame(&mut stream).await?;
    let mut capabilities = vec![6, 17];
    if let Some((_, selected)) = &catalog {
        assert!(
            decode_wire_envelope(&bootstrap)?
                .client_bootstrap()?
                .supported_capabilities
                .contains(&CAPABILITY_ACTOR_SPELL_CATALOG_DIRECTION_V1)
        );
        capabilities.push(CAPABILITY_ACTOR_SPELL_CATALOG_V1);
        if *selected {
            capabilities.extend([
                actor_spell::CAPABILITY_SPELL_AIM_MODE_V1,
                CAPABILITY_ACTOR_SPELL_CATALOG_DIRECTION_V1,
            ]);
        }
    }
    write_frame(
        &mut stream,
        &encode_server_accepted(&ServerAcceptedValue {
            game_session_id: GameSessionId::decode(&id(1))?,
            world_id: WorldId::decode(&id(2))?,
            channel_id: ChannelId::decode(&id(3))?,
            connection_generation: 1,
            current_server_sequence: 0,
            next_command_id: 1,
            schema_revision: 1,
            selected_capabilities: &capabilities,
        })?,
    )
    .await?;
    let mut snapshot = WorldSpatialEntitiesSnapshot {
        content_generation: [1; 32],
        actor_position: ActorPosition {
            x: 100,
            y: 200,
            floor: 7,
        },
        own_identity: [5; 16],
        entities: vec![world_spatial_entities::WorldSpatialEntity {
            motion: None,
            entity: EntityRef {
                identity: [5; 16],
                generation: 1,
            },
            kind: world_spatial_entities::EntityKind::Player,
            display_name: None,
            position: ActorPosition {
                x: 100,
                y: 200,
                floor: 7,
            },
            detail: world_spatial_entities::EntityDetail::Actor {
                direction: world_spatial::StepDirection::South,
                appearance_ref: 1,
                health_percent: 100,
            },
        }],
    };
    if targeted {
        let mut target = snapshot.entities[0];
        target.entity = EntityRef {
            identity: [7; 16],
            generation: 3,
        };
        // The caster faces south. The held target stands east.
        target.position.x += 2;
        snapshot.entities.push(target);
    }
    let spatial = world_spatial_entities::encode_world_spatial_entities_snapshot(&snapshot)
        .map_err(|e| format!("spatial: {e:?}"))?;
    let overlay =
        encode_world_object_overlay_snapshot(&[]).map_err(|e| format!("overlay: {e:?}"))?;
    let combat = attack::encode_actor_combat_state(&ActorCombatState {
        target: targeted.then_some(EntityRef {
            identity: [7; 16],
            generation: 3,
        }),
        modes: FightModes::DEFAULT,
        in_fight: targeted,
    })
    .map_err(|e| format!("combat: {e:?}"))?;
    let mut domains = vec![
        DomainSnapshot {
            domain_id: world_spatial::STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY,
            revision: 1,
            snapshot_type: world_spatial_entities::SNAPSHOT_TYPE_WORLD_SPATIAL_ENTITIES_V2,
            payload: &spatial,
        },
        DomainSnapshot {
            domain_id: world_object::STATE_DOMAIN_WORLD_OBJECT_OVERLAY,
            revision: 1,
            snapshot_type: world_object::SNAPSHOT_TYPE_WORLD_OBJECT_OVERLAY_V1,
            payload: &overlay,
        },
        DomainSnapshot {
            domain_id: attack::STATE_DOMAIN_ACTOR_COMBAT_STATE,
            revision: 1,
            snapshot_type: attack::SNAPSHOT_TYPE_ACTOR_COMBAT_STATE_V1,
            payload: &combat,
        },
    ];
    if let Some((payload, _)) = &catalog {
        domains.push(DomainSnapshot {
            domain_id: STATE_DOMAIN_ACTOR_SPELL_CATALOG,
            revision: 1,
            snapshot_type: 1,
            payload,
        });
    }
    for frame in encode_single_chunk_snapshot(1, 1, 10, &domains)? {
        write_frame(&mut stream, &frame).await?;
    }
    let bytes = read_frame(&mut stream).await?;
    let command = decode_wire_envelope(&bytes)?.client_command(1)?;
    assert_eq!(
        command.command_type,
        actor_spell::COMMAND_TYPE_WORLD_ACTOR_SPELL_CAST_INTENT
    );
    if catalog.is_some_and(|(_, selected)| selected) {
        let cast = actor_spell::decode_aimed_spell_cast_intent(command.payload)
            .map_err(|e| format!("spell: {e:?}"))?;
        assert_eq!(cast.intent, expected);
        assert_eq!(
            cast.aim_mode,
            match expected.target {
                actor_spell::SpellTarget::Position(_) => Some(actor_spell::SpellAimMode::Cursor),
                _ => (!expected.aim_at_target).then_some(actor_spell::SpellAimMode::Facing),
            }
        );
    } else {
        assert_eq!(
            actor_spell::decode_spell_cast_intent(command.payload)
                .map_err(|e| format!("spell: {e:?}"))?,
            expected
        );
    }
    // A normal refusal needs no vitals delta; it must reach the native feedback unchanged.
    write_frame(
        &mut stream,
        &encode_command_result(
            1,
            11,
            command.command_id,
            reply.0,
            &reply.1,
        )?,
    )
    .await?;
    Ok(stream)
}

pub(crate) async fn open_spell_peer(
    targeted: bool,
    expected: SpellCastIntent,
    catalog: Option<(Vec<u8>, bool)>,
) -> Result<(Session<DuplexStream>, Peer), Error> {
    open_spell_peer_with_reply(
        targeted,
        expected,
        catalog,
        (CommandStatus::Accepted, actor_spell::encode_spell_cast_result(SpellCastDisposition::TargetIllegal)),
    ).await
}

pub(crate) async fn open_spell_peer_with_reply(
    targeted: bool,
    expected: SpellCastIntent,
    catalog: Option<(Vec<u8>, bool)>,
    reply: (CommandStatus, Vec<u8>),
) -> Result<(Session<DuplexStream>, Peer), Error> {
    let (client, server) = tokio::io::duplex(64 * 1024);
    let mut needed = vec![6, 17];
    if catalog.is_some() {
        needed.extend([
            CAPABILITY_ACTOR_SPELL_CATALOG_V1,
            actor_spell::CAPABILITY_SPELL_AIM_MODE_V1,
            CAPABILITY_ACTOR_SPELL_CATALOG_DIRECTION_V1,
        ]);
    }
    let capabilities: Vec<_> = oteryn_session::CLIENT_SUPPORTED_CAPABILITIES
        .iter()
        .copied()
        .filter(|id| needed.contains(id))
        .collect();
    let peer = tokio::spawn(peer(server, targeted, expected, catalog, reply));
    let session = Session::admit(
        client,
        Admission {
            appearance_items: None,
            schema_revision: 1,
            character_id: CharacterId::decode(&id(4))?,
            admission_material: b"grant",
            client_build_id: "native-bar-wire-test",
            supported_capabilities: &capabilities,
            deadline: Duration::from_secs(5),
        },
    )
    .await?;
    Ok((session, peer))
}
