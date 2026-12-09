use oteryn_client::play::{BarAction, PlayEvent, play_channel, run_session};
use oteryn_client_ui::chat::{Mode, panel_text};
use oteryn_protocol_oteryn as wire;
use oteryn_session::{Admission, CLIENT_SUPPORTED_CAPABILITIES, Session, read_frame, write_frame};
use std::{num::NonZeroU32, time::Duration};
use wire::actor_spell_v2::{
    CAPABILITY_ACTOR_SPELL_PARAMETERS_V2, COMMAND_TYPE_WORLD_ACTOR_SPELL_CAST_PARAMETERS_V2,
    decode_parameter_spell_cast_intent, decode_parameter_spell_cast_result,
};

type Error = Box<dyn std::error::Error + Send + Sync>;
const WAIT: Duration = Duration::from_secs(5);
const WORDS: &str = "exiva \"Alice Smith\"";
const FOUND: &str = "Alice Smith is far to the north.";
const ABSENT: &str = "A player with this name is not online.";
const SELECTED: &[u32] = &[4, 6, 7, 287, CAPABILITY_ACTOR_SPELL_PARAMETERS_V2];

// Fixed Exiva response bodies keep the replay independent of server encoders.
const SAY_FOUND_LINE: &[u8] = b"\x08\x02\x22\x04Game\x3a\x20Alice Smith is far to the north.";
const SAY_ABSENT_LINE: &[u8] =
    b"\x08\x02\x22\x04Game\x3a\x26A player with this name is not online.";
const NAMED_FOUND: &[u8] =
    b"\x08\x02\x12\x02\x08\x01\x1a\x24\x0a\x20Alice Smith is far to the north.\x10\x03";
const NAMED_ABSENT: &[u8] =
    b"\x08\x02\x12\x02\x08\x0a\x1a\x2a\x0a\x26A player with this name is not online.\x10\x02";

fn id(marker: u8) -> [u8; 16] {
    let mut id = [marker; 16];
    id[6] = 0x70;
    id[8] = 0x80;
    id
}

async fn join(peer: &mut tokio::io::DuplexStream) -> Result<(), Error> {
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
            selected_capabilities: SELECTED,
        })?,
    )
    .await?;
    let position = wire::world_spatial::ActorPosition {
        x: 100,
        y: 200,
        floor: 7,
    };
    use wire::world_spatial_entities as entities;
    let spatial =
        entities::encode_world_spatial_entities_snapshot(&entities::WorldSpatialEntitiesSnapshot {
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
        })
        .map_err(|error| format!("{error:?}"))?;
    let overlay = wire::world_object::encode_world_object_overlay_snapshot(&[])
        .map_err(|error| format!("{error:?}"))?;
    let catalog = wire::actor_spell_catalog::encode_catalog(&[
        wire::actor_spell_catalog::SpellCatalogEntry {
            cast_index: 71,
            name: "Find Person".into(),
            words: "exiva".into(),
            level: 8,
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
    let domains = [
        (1, 2, spatial.as_slice()),
        (2, 1, overlay.as_slice()),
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
fn native_say_renders_only_private_game_text_for_exiva_success_and_refusal() -> Result<(), Error> {
    replay(false)
}

#[test]
fn named_spell_replays_exiva_success_and_refusal_with_own_visuals_and_no_public_echo()
-> Result<(), Error> {
    replay(true)
}

fn replay(named: bool) -> Result<(), Error> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?
                .block_on(async { tokio::time::timeout(WAIT, exercise(named)).await? })
        })?
        .join()
        .map_err(|_| "Exiva wire replay thread panicked")?
}

async fn exercise(named: bool) -> Result<(), Error> {
    let (stream, mut peer) = tokio::io::duplex(64 * 1024);
    let (session, joined) = tokio::join!(
        Session::admit(
            stream,
            Admission {
                appearance_items: None,
                schema_revision: 1,
                character_id: wire::CharacterId::decode(&id(4))?,
                admission_material: b"grant",
                client_build_id: "f-c05-exiva",
                supported_capabilities: CLIENT_SUPPORTED_CAPABILITIES,
                deadline: WAIT,
            }
        ),
        join(&mut peer),
    );
    joined?;
    let (link, commands, outbox) = play_channel();
    let task = tokio::spawn(run_session(session?, commands, outbox));
    while link.spell_catalog_panel().catalog.entries().is_empty() || !link.chat_panel().selected {
        tokio::task::yield_now().await;
    }
    if named {
        assert!(link.assign_bar_action(
            0,
            BarAction::Text {
                text: WORDS.into(),
                send_automatically: true,
            }
        ));
    }
    let mut sequence = 0;
    for (offset, (status, text, chat_reply, chat_line, named_reply, effect_id)) in [
        (
            wire::CommandStatus::Accepted,
            FOUND,
            &b"\x08\x01"[..],
            SAY_FOUND_LINE,
            NAMED_FOUND,
            13,
        ),
        (
            wire::CommandStatus::Rejected,
            ABSENT,
            &b"\x08\x09"[..],
            SAY_ABSENT_LINE,
            NAMED_ABSENT,
            3,
        ),
    ]
    .into_iter()
    .enumerate()
    {
        if named {
            link.cast_spell_slot(NonZeroU32::MIN);
        } else {
            link.chat_text(WORDS.into());
            link.chat_request(Mode::Say, "");
        }
        let bytes = read_frame(&mut peer).await?;
        let command = wire::decode_wire_envelope(&bytes)?.client_command(1)?;
        if named {
            assert_eq!(
                command.command_type,
                COMMAND_TYPE_WORLD_ACTOR_SPELL_CAST_PARAMETERS_V2
            );
            let cast = decode_parameter_spell_cast_intent(command.payload)
                .map_err(|error| format!("{error:?}"))?;
            assert_eq!(cast.intent.spell.get(), 71);
            assert_eq!(cast.parameter.as_deref(), Some("Alice Smith"));
        } else {
            assert_eq!(command.command_type, wire::chat::COMMAND_TYPE_CHAT_INTENT);
            assert_eq!(
                command.payload,
                b"\x0a\x17\x08\x01\x12\x13exiva \"Alice Smith\""
            );
            sequence += 1;
            let revision = u64::try_from(offset)? + 1;
            write_frame(
                &mut peer,
                &wire::encode_state_delta(1, sequence, 12, revision, revision + 1, 1, chat_line)?,
            )
            .await?;
        }
        sequence += 1;
        let payload = if named { named_reply } else { chat_reply };
        write_frame(
            &mut peer,
            &wire::encode_command_result(1, sequence, command.command_id, status, payload)?,
        )
        .await?;
        if named {
            let position = wire::world_spatial::ActorPosition {
                x: 100,
                y: 200,
                floor: 7,
            };
            let expected = wire::presentation::PresentationEventKind::MagicEffect {
                position,
                effect_id,
                source: wire::presentation::PresentationSource::Own,
            };
            loop {
                if let Some(PlayEvent::Pushed(pushed)) = link.poll()
                    && !pushed.visuals.is_empty()
                {
                    assert_eq!(pushed.visuals, [expected]);
                    break;
                }
                tokio::task::yield_now().await;
            }
            let reply = decode_parameter_spell_cast_result(payload)
                .map_err(|error| format!("{error:?}"))?;
            let (rendered, _) =
                oteryn_client_ui::spell_action_bar::parameter_cast_feedback(&reply, position);
            assert_eq!(rendered, text);
            assert!(link.chat_panel().lines.is_empty());
        } else {
            loop {
                let panel = link.chat_panel();
                if !panel.pending && panel.lines.len() > offset {
                    assert_eq!(panel.lines.len(), offset + 1);
                    assert!(panel_text(&panel).contains(&format!("[Private] Game: {text}")));
                    assert!(panel.lines.iter().all(|line| matches!(line,
                        oteryn_client_runtime::chat_public_channels::ChatLine::Private { speaker_name, .. } if speaker_name == "Game"
                    )));
                    break;
                }
                tokio::task::yield_now().await;
            }
        }
    }
    task.abort();
    Ok(())
}
