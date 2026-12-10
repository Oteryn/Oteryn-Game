//! Replay spell wire payloads through the native bar, play session and HUD.
use oteryn_client::play::{PlayLink, PlayView, play_channel, run_session};
use oteryn_protocol_oteryn::actor_spell::{self, ActorVitals};
use oteryn_protocol_oteryn::attack::{self, ActorCombatState, FightModes};
use oteryn_protocol_oteryn::world_object::{self, encode_world_object_overlay_snapshot};
use oteryn_protocol_oteryn::world_spatial::{self, ActorPosition};
use oteryn_protocol_oteryn::world_spatial_entities::{
    self, EntityRef, WorldSpatialEntitiesSnapshot,
};
use oteryn_protocol_oteryn::{
    ChannelId, DomainSnapshot, GameSessionId, ServerAcceptedValue, WorldId, decode_wire_envelope,
    encode_command_result, encode_server_accepted, encode_single_chunk_snapshot,
    encode_state_delta,
};
use oteryn_session::{Admission, CharacterId, CommandStatus, Session, read_frame, write_frame};
use std::num::NonZeroU32;
use std::time::Duration;
use tokio::io::{AsyncReadExt, DuplexStream};

type Error = Box<dyn std::error::Error + Send + Sync>;

const HELD: EntityRef = EntityRef {
    identity: [7; 16],
    generation: 3,
};

fn id(marker: u8) -> [u8; 16] {
    [
        0x01, 0x8f, 0x00, 0x00, 0x00, 0x00, 0x70, 0x00, 0x80, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        marker,
    ]
}

const CAPABILITIES: [u32; 2] = [6, 17];
const TARGET_CAST: [u8; 6] = [0x08, 9, 0x10, 2, 0x20, 1];
const REPLACEMENT: EntityRef = EntityRef {
    identity: [8; 16],
    generation: 4,
};
const CAST: [u8; 2] = [0x08, 1];
const TARGET_ILLEGAL: [u8; 2] = [0x08, 9];

fn vitals(mana: u32) -> Result<Vec<u8>, Error> {
    actor_spell::encode_actor_vitals(&ActorVitals {
        health: 150,
        max_health: 150,
        mana,
        max_mana: 40,
        soul: 0,
        harmony: 0,
        serene: false,
        death_occurrence_id: None,
    })
    .map_err(|e| format!("{e:?}").into())
}

async fn peer(mut stream: DuplexStream) -> Result<(), Error> {
    read_frame(&mut stream).await?;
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
            selected_capabilities: &CAPABILITIES,
        })?,
    )
    .await?;
    let position = ActorPosition {
        x: 100,
        y: 200,
        floor: 7,
    };
    let own = world_spatial_entities::WorldSpatialEntity {
        motion: None,
        entity: EntityRef {
            identity: [5; 16],
            generation: 1,
        },
        kind: world_spatial_entities::EntityKind::Player,
        display_name: None,
        position,
        detail: world_spatial_entities::EntityDetail::Actor {
            direction: world_spatial::StepDirection::South,
            appearance_ref: 1,
            health_percent: 100,
        },
    };
    let east = world_spatial_entities::WorldSpatialEntity {
        entity: HELD,
        position: ActorPosition {
            x: position.x + 2,
            ..position
        },
        ..own
    };
    let west = world_spatial_entities::WorldSpatialEntity {
        entity: REPLACEMENT,
        position: ActorPosition {
            x: position.x - 2,
            ..position
        },
        ..own
    };
    let spatial = world_spatial_entities::encode_world_spatial_entities_snapshot(
        &WorldSpatialEntitiesSnapshot {
            content_generation: [1; 32],
            actor_position: position,
            own_identity: own.entity.identity,
            entities: vec![own, east, west],
        },
    )
    .map_err(|e| format!("spatial: {e:?}"))?;
    let overlay =
        encode_world_object_overlay_snapshot(&[]).map_err(|e| format!("overlay: {e:?}"))?;
    let combat = attack::encode_actor_combat_state(&ActorCombatState {
        target: Some(HELD),
        modes: FightModes::DEFAULT,
        in_fight: true,
    })
    .map_err(|e| format!("combat: {e:?}"))?;
    let initial_vitals = vitals(40)?;
    for frame in encode_single_chunk_snapshot(
        1,
        1,
        10,
        &[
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
                domain_id: actor_spell::STATE_DOMAIN_ACTOR_VITALS,
                revision: 1,
                snapshot_type: actor_spell::SNAPSHOT_TYPE_ACTOR_VITALS_V1,
                payload: &initial_vitals,
            },
            DomainSnapshot {
                domain_id: attack::STATE_DOMAIN_ACTOR_COMBAT_STATE,
                revision: 1,
                snapshot_type: attack::SNAPSHOT_TYPE_ACTOR_COMBAT_STATE_V1,
                payload: &combat,
            },
        ],
    )? {
        write_frame(&mut stream, &frame).await?;
    }

    for (command_id, sequence, reply) in [(1, 11, CAST), (2, 14, TARGET_ILLEGAL)] {
        let bytes = read_frame(&mut stream).await?;
        let command = decode_wire_envelope(&bytes)?.client_command(1)?;
        assert_eq!(
            command.command_type,
            actor_spell::COMMAND_TYPE_WORLD_ACTOR_SPELL_CAST_INTENT
        );
        assert_eq!(command.command_id, command_id);
        assert_eq!(command.payload, TARGET_CAST);
        write_frame(
            &mut stream,
            &encode_command_result(1, sequence, command_id, CommandStatus::Accepted, &reply)?,
        )
        .await?;
        if command_id == 1 {
            write_frame(
                &mut stream,
                &encode_state_delta(
                    1,
                    12,
                    actor_spell::STATE_DOMAIN_ACTOR_VITALS,
                    1,
                    2,
                    actor_spell::DELTA_TYPE_ACTOR_VITALS_V1,
                    &vitals(32)?,
                )?,
            )
            .await?;
            let replacement = attack::encode_actor_combat_state(&ActorCombatState {
                target: Some(REPLACEMENT),
                modes: FightModes::DEFAULT,
                in_fight: true,
            })
            .map_err(|e| format!("combat: {e:?}"))?;
            write_frame(
                &mut stream,
                &encode_state_delta(
                    1,
                    13,
                    attack::STATE_DOMAIN_ACTOR_COMBAT_STATE,
                    1,
                    2,
                    attack::DELTA_TYPE_ACTOR_COMBAT_STATE_V1,
                    &replacement,
                )?,
            )
            .await?;
        }
    }
    assert_eq!(stream.read(&mut [0]).await?, 0, "unexpected extra cast");
    Ok(())
}

async fn wait_for_feedback(
    view: &mut PlayView,
    link: &PlayLink,
    text: &str,
    mana: u32,
) -> Result<(), Error> {
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            view.tick(link)
                .map_err(|end| format!("play ended: {end:?}"))?;
            if view.combat_status().contains(text)
                && view.resource_status().contains(&format!("MP {mana}/40"))
            {
                return Ok::<_, Error>(());
            }
            tokio::task::yield_now().await;
        }
    })
    .await?
}

#[test]
fn f_c18a_native_bar_replays_cast_and_target_refusal_across_target_replacement() -> Result<(), Error>
{
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| -> Result<(), Error> {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?
                .block_on(async {
                    let (client, server) = tokio::io::duplex(64 * 1024);
                    let peer = tokio::spawn(peer(server));
                    let session = Session::admit(
                        client,
                        Admission {
                            appearance_items: None,
                            schema_revision: 1,
                            character_id: CharacterId::decode(&id(4))?,
                            admission_material: b"grant",
                            client_build_id: "c18a-target-replacement",
                            supported_capabilities: &CAPABILITIES,
                            deadline: Duration::from_secs(5),
                        },
                    )
                    .await?;
                    let mut view = PlayView::from_join(session.join_snapshot())?;
                    let (link, commands, outbox) = play_channel();
                    let play = tokio::spawn(run_session(session, commands, outbox));
                    tokio::time::timeout(Duration::from_secs(5), async {
                        while !link.actor_vitals().is_some_and(|vitals| vitals.mana == 40) {
                            tokio::task::yield_now().await;
                        }
                    })
                    .await?;
                    assert!(link.spell_bar_bind(&[
                        "9".into(),
                        String::new(),
                        String::new(),
                        String::new()
                    ]));
                    link.cast_spell_slot(NonZeroU32::MIN);
                    wait_for_feedback(&mut view, &link, "Spell cast", 32).await?;
                    tokio::time::timeout(Duration::from_secs(5), async {
                        while link.battle_panel().combat.and_then(|state| state.target)
                            != Some(REPLACEMENT)
                        {
                            view.tick(&link)
                                .map_err(|end| format!("play ended: {end:?}"))?;
                            tokio::task::yield_now().await;
                        }
                        Ok::<_, Error>(())
                    })
                    .await??;
                    link.cast_spell_slot(NonZeroU32::MIN);
                    wait_for_feedback(&mut view, &link, "Illegal target", 32).await?;
                    play.abort();
                    assert!(play.await.is_err_and(|error| error.is_cancelled()));
                    tokio::time::timeout(Duration::from_secs(5), peer).await???;
                    Ok(())
                })
        })?
        .join()
        .map_err(|_| "native bar thread panicked")?
}
