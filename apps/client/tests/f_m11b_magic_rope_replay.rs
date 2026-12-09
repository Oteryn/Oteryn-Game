use oteryn_client::play::{BarAction, PlayEvent, play_channel, run_session};
use oteryn_protocol_oteryn as wire;
use oteryn_session::{Admission, CLIENT_SUPPORTED_CAPABILITIES, Session, read_frame, write_frame};
use std::{num::NonZeroU32, time::Duration};
use wire::actor_spell_v2::CAPABILITY_ACTOR_SPELL_PARAMETERS_V2;
use wire::presentation::{PresentationEventKind, PresentationSource};
use wire::world_spatial::ActorPosition;

type Error = Box<dyn std::error::Error + Send + Sync>;
const WAIT: Duration = Duration::from_secs(5);

// V2 command-result payloads for the two paid callback outcomes. Keep the bytes
// fixed so the replay exercises the client's decoder as well as the HUD.
const TELEPORT: &[u8] = &[8, 2, 18, 2, 8, 1, 26, 4, 10, 0, 16, 4];
const POFF: &[u8] = &[8, 2, 18, 2, 8, 1, 26, 4, 10, 0, 16, 2];
const PAID_VITALS: &[u8] = &[8, 100, 16, 100, 24, 80, 32, 100];

fn id(marker: u8) -> [u8; 16] {
    let mut id = [marker; 16];
    id[6] = 0x70;
    id[8] = 0x80;
    id
}

async fn join(peer: &mut tokio::io::DuplexStream, selected: &[u32]) -> Result<(), Error> {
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
            selected_capabilities: selected,
        })?,
    )
    .await?;
    let position = wire::world_spatial::ActorPosition {
        x: 100,
        y: 200,
        floor: 8,
    };
    let (spatial_type, spatial) = if selected.contains(&6) {
        use wire::world_spatial_entities as entities;
        (
            2,
            entities::encode_world_spatial_entities_snapshot(
                &entities::WorldSpatialEntitiesSnapshot {
                    content_generation: [1; 32],
                    actor_position: position,
                    own_identity: [5; 16],
                    entities: vec![entities::WorldSpatialEntity {
                        motion: None,
                        entity: entities::EntityRef {
                            identity: [5; 16],
                            generation: 1,
                        },
                        kind: entities::EntityKind::Player,
                        display_name: None,
                        position,
                        detail: entities::EntityDetail::Actor {
                            direction: wire::world_spatial::StepDirection::South,
                            appearance_ref: 1,
                            health_percent: 100,
                        },
                    }],
                },
            )
            .map_err(|error| format!("{error:?}"))?,
        )
    } else {
        (
            1,
            wire::world_spatial::encode_world_spatial(
                &wire::world_spatial::WorldSpatialObservation {
                    content_generation: [1; 32],
                    actor_position: position,
                },
            ),
        )
    };
    let overlay = wire::world_object::encode_world_object_overlay_snapshot(&[])
        .map_err(|error| format!("{error:?}"))?;
    let catalog = wire::actor_spell_catalog::encode_catalog(&[
        wire::actor_spell_catalog::SpellCatalogEntry {
            cast_index: 71,
            name: "Magic Rope".into(),
            words: "exani tera".into(),
            level: 9,
            mana: 20,
            mana_percent: false,
            soul: 0,
            learned: true,
            available: true,
            cooldown_groups: vec![],
            rune_item: None,
            needs_direction: None,
            target_or_direction: None,
        },
    ])
    .map_err(|error| format!("{error:?}"))?;
    let chat = wire::chat::encode_chat_rooms(wire::chat::ChatRoomSet::default());
    let vitals = [8, 100, 16, 100, 24, 100, 32, 100];
    let domains = [
        (1, spatial_type, spatial.as_slice()),
        (2, 1, overlay.as_slice()),
        (3, 1, vitals.as_slice()),
        (12, 1, chat.as_slice()),
        (100, 1, catalog.as_slice()),
    ];
    let domains = domains.map(|(domain_id, snapshot_type, payload)| wire::DomainSnapshot {
        domain_id,
        revision: 1,
        snapshot_type,
        payload,
    });
    for frame in wire::encode_single_chunk_snapshot(1, 1, 0, &domains)? {
        write_frame(peer, &frame).await?;
    }
    Ok(())
}

#[test]
fn magic_rope_cast_replay_updates_mana_floor_and_private_teleport() -> Result<(), Error> {
    replay(
        TELEPORT,
        Some(ActorPosition {
            x: 100,
            y: 201,
            floor: 7,
        }),
        11,
    )
}

#[test]
fn magic_rope_paid_poff_replay_updates_mana_and_private_effect_without_moving() -> Result<(), Error>
{
    replay(POFF, None, 3)
}

fn replay(
    result: &'static [u8],
    destination: Option<ActorPosition>,
    effect_id: u32,
) -> Result<(), Error> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?
                .block_on(async {
                    tokio::time::timeout(WAIT, replay_session(result, destination, effect_id))
                        .await?
                })
        })?
        .join()
        .map_err(|_| "Magic Rope replay thread panicked")?
}

async fn replay_session(
    result: &[u8],
    destination: Option<ActorPosition>,
    effect_id: u32,
) -> Result<(), Error> {
    let selected = &[4, 6, 7, 287, CAPABILITY_ACTOR_SPELL_PARAMETERS_V2];
    let (stream, mut peer) = tokio::io::duplex(64 * 1024);
    let (session, joined) = tokio::join!(
        Session::admit(
            stream,
            Admission {
                appearance_items: None,
                schema_revision: 1,
                character_id: wire::CharacterId::decode(&id(4))?,
                admission_material: b"grant",
                client_build_id: "magic-rope-replay",
                supported_capabilities: CLIENT_SUPPORTED_CAPABILITIES,
                deadline: WAIT,
            }
        ),
        join(&mut peer, selected),
    );
    joined?;
    let session = session?;
    let origin = ActorPosition {
        x: 100,
        y: 200,
        floor: 8,
    };
    assert_eq!(session.world_spatial().actor_position, origin);
    let (link, commands, outbox) = play_channel();
    let task = tokio::spawn(run_session(session, commands, outbox));
    while link.spell_catalog_panel().catalog.entries().is_empty() {
        assert!(
            !task.is_finished(),
            "play loop ended before publishing the catalogue"
        );
        tokio::task::yield_now().await;
    }
    assert_eq!(link.actor_vitals().ok_or("initial HUD vitals")?.mana, 100);
    let at = destination.unwrap_or(origin);
    let mut position = origin;
    assert!(link.assign_bar_action(
        0,
        BarAction::Spell {
            name: "Magic Rope".into(),
            words: "exani tera".into(),
            aim: Default::default(),
        }
    ));
    link.cast_spell_slot(NonZeroU32::MIN);
    let request = read_frame(&mut peer).await?;
    let command = wire::decode_wire_envelope(&request)?.client_command(1)?;
    assert_eq!(
        command.command_type,
        wire::actor_spell_v2::COMMAND_TYPE_WORLD_ACTOR_SPELL_CAST_PARAMETERS_V2
    );
    let cast = wire::actor_spell_v2::decode_parameter_spell_cast_intent(command.payload)
        .map_err(|error| format!("{error:?}"))?;
    assert_eq!(cast.intent.spell.get(), 71);
    assert_eq!(cast.parameter, None);

    write_frame(
        &mut peer,
        &wire::encode_command_result(
            1,
            1,
            command.command_id,
            wire::CommandStatus::Accepted,
            result,
        )?,
    )
    .await?;
    write_frame(
        &mut peer,
        &wire::encode_state_delta(1, 2, 3, 1, 2, 1, PAID_VITALS)?,
    )
    .await?;
    if let Some(actor_position) = destination {
        let delta = wire::world_spatial_entities::encode_world_spatial_entities_delta(
            &wire::world_spatial_entities::WorldSpatialEntitiesDelta {
                content_generation: [1; 32],
                actor_position,
                enter: vec![],
                update: vec![],
                leave: vec![],
            },
        )
        .map_err(|error| format!("{error:?}"))?;
        write_frame(
            &mut peer,
            &wire::encode_state_delta(1, 3, 1, 1, 2, 2, &delta)?,
        )
        .await?;
    }

    let mut effects = Vec::new();
    while effects.is_empty()
        || link.actor_vitals().is_none_or(|vitals| vitals.mana != 80)
        || position != at
    {
        if let Some(PlayEvent::Pushed(pushed)) = link.poll() {
            position = pushed.own.unwrap_or(position);
            effects.extend(pushed.visuals);
            assert!(pushed.chat_lines.is_empty());
        }
        assert!(
            !task.is_finished(),
            "play loop ended before publishing the cast"
        );
        tokio::task::yield_now().await;
    }
    assert_eq!(position, at);
    assert_eq!(
        effects,
        [PresentationEventKind::MagicEffect {
            position: origin,
            effect_id,
            source: PresentationSource::Own
        }]
    );
    task.abort();
    let _ = task.await;
    Ok(())
}
