//! C17b uses the shipped PlayView movement input, session task and scene projection.
use super::session_loop::dispatch_step;
use super::session_stepper::publish;
use super::{PlayView, StepDir, Stepper, play_channel};
use crate::combat_input::PlayCommand;
use oteryn_session::test_support::wire::{
    CommandStatus, Direction, MessageType, actor_spell, decode_command_result,
    decode_server_accepted, decode_wire_envelope, world_spatial,
};
use oteryn_session::{
    Admission, CLIENT_SUPPORTED_CAPABILITIES, CharacterId, EntityRef, Session,
    SpellCastDisposition, StepDirection, read_frame, write_frame,
};
use std::time::Duration;

type BoxError = Box<dyn std::error::Error + Send + Sync>;

fn to_arrow(direction: StepDirection) -> StepDir {
    match direction {
        StepDirection::North => StepDir::North,
        StepDirection::East => StepDir::East,
        StepDirection::South => StepDir::South,
        StepDirection::West => StepDir::West,
        StepDirection::NorthEast => StepDir::NorthEast,
        StepDirection::SouthEast => StepDir::SouthEast,
        StepDirection::SouthWest => StepDir::SouthWest,
        StepDirection::NorthWest => StepDir::NorthWest,
    }
}

fn replay_live(directory: &std::path::Path) -> Result<(), BoxError> {
    use serde_json::Value;
    let expected: Value =
        serde_json::from_slice(&std::fs::read(directory.join("c17b-expected.json"))?)?;
    assert_eq!(
        expected["run"].as_str(),
        directory.file_name().and_then(|name| name.to_str())
    );
    assert_ne!(expected["caster"], expected["observer"]);
    let cast_bytes = std::fs::read(directory.join("c17b-cast.bin"))?;
    let cast_frame = decode_wire_envelope(&cast_bytes)?;
    cast_frame.validate(Direction::ServerToClient, true)?;
    assert_eq!(cast_frame.message_type(), MessageType::CommandResult);
    let reply = decode_command_result(cast_frame.payload())?;
    assert_eq!(reply.status, CommandStatus::Accepted);
    assert_eq!(Some(reply.command_id), expected["cast_command"].as_u64());
    assert_eq!(
        Some(cast_frame.server_sequence()),
        expected["cast_sequence"].as_u64()
    );
    assert_eq!(
        actor_spell::decode_spell_cast_result(reply.payload)
            .map_err(|error| format!("{error:?}"))?,
        SpellCastDisposition::Cast
    );
    let caster_admission: Vec<Vec<u8>> =
        serde_json::from_value(expected["caster_admission"].clone())?;
    let caster_join =
        decode_wire_envelope(caster_admission.first().ok_or("missing caster admission")?)?;
    assert_eq!(caster_join.message_type(), MessageType::ServerAccepted);
    let caster_join = decode_server_accepted(caster_join.payload())?;
    let caster_id = u128::from_be_bytes(*caster_join.game_session_id.as_bytes());
    assert_eq!(
        expected["caster"]
            .as_str()
            .ok_or("missing caster ID")?
            .replace('-', ""),
        format!("{caster_id:032x}")
    );
    assert_eq!(
        cast_frame.connection_generation(),
        caster_join.connection_generation
    );
    let caster_commands: Vec<Vec<u8>> =
        serde_json::from_value(expected["caster_commands"].clone())?;
    let cast_commands = caster_commands
        .iter()
        .map(|raw| {
            let envelope = decode_wire_envelope(raw)?;
            let command = envelope.client_command(caster_join.connection_generation)?;
            if let Some(session) = envelope.client_command_session_id()? {
                assert_eq!(session, caster_join.game_session_id.as_bytes());
            }
            Ok::<_, BoxError>(command)
        })
        .collect::<Result<Vec<_>, _>>()?;
    let [command] = cast_commands.as_slice() else {
        return Err("C17b capture must contain exactly one cast command".into());
    };
    assert_eq!(command.command_id, reply.command_id);
    assert_eq!(
        command.command_type,
        actor_spell::COMMAND_TYPE_WORLD_ACTOR_SPELL_CAST_INTENT
    );
    let caster_frames: Vec<Vec<u8>> = serde_json::from_value(expected["caster_frames"].clone())?;
    let mut previous = expected["caster_before_sequence"]
        .as_u64()
        .ok_or("missing pre-cast sequence")?;
    let mut hits = 0;
    for raw in caster_frames {
        let frame = decode_wire_envelope(&raw)?;
        if frame.server_sequence() != 0 {
            assert_eq!(
                frame.connection_generation(),
                caster_join.connection_generation
            );
            assert_eq!(Some(frame.server_sequence()), previous.checked_add(1));
            previous = frame.server_sequence();
        }
        hits += usize::from(raw == cast_bytes);
    }
    assert_eq!(
        hits, 1,
        "the cast result must occur exactly once in its live caster stream"
    );
    let received: Vec<Vec<u8>> = serde_json::from_value(expected["received"].clone())?;
    let commands: Vec<Vec<u8>> = serde_json::from_value(expected["commands"].clone())?;
    let character: [u8; 16] = serde_json::from_value(expected["observer_character"].clone())?;
    let target = EntityRef {
        identity: serde_json::from_value(expected["identity"].clone())?,
        generation: expected["generation"]
            .as_u64()
            .ok_or("missing C17b generation")?,
    };
    let last_sequence = expected["observer_sequence"]
        .as_u64()
        .ok_or("missing C17b observer sequence")?;
    assert!(!commands.is_empty());
    let accepted = decode_wire_envelope(received.first().ok_or("no original C17b admission")?)?;
    assert_eq!(accepted.message_type(), MessageType::ServerAccepted);
    let accepted = decode_server_accepted(accepted.payload())?;
    let accepted_session = *accepted.game_session_id.as_bytes();
    let session = &accepted_session;
    let hex = |bytes: &[u8]| {
        bytes
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>()
    };
    let session = format!(
        "{}-{}-{}-{}-{}",
        hex(&session[..4]),
        hex(&session[4..6]),
        hex(&session[6..8]),
        hex(&session[8..10]),
        hex(&session[10..])
    );
    assert_eq!(expected["observer"].as_str(), Some(session.as_str()));
    let directions = commands
        .iter()
        .map(|bytes| -> Result<_, BoxError> {
            let envelope = decode_wire_envelope(bytes)?;
            let command = envelope.client_command(accepted.connection_generation)?;
            assert_eq!(
                command.command_type,
                world_spatial::COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT
            );
            Ok(to_arrow(
                world_spatial::decode_step_intent_selected(
                    &accepted.selected_capabilities,
                    command.payload,
                )
                .map_err(|error| format!("{error:?}"))?,
            ))
        })
        .collect::<Result<Vec<_>, _>>()?;
    let schema_revision = accepted.schema_revision;
    let mut results = Vec::new();
    for bytes in &received {
        let envelope = decode_wire_envelope(bytes)?;
        if envelope.message_type() == MessageType::CommandResult {
            let result = decode_command_result(envelope.payload())?;
            assert_eq!(result.status, CommandStatus::Accepted);
            results.push((result.command_id, envelope.server_sequence()));
        }
    }
    assert_eq!(results.len(), directions.len());
    let original = received
        .iter()
        .rev()
        .find(|bytes| {
            decode_wire_envelope(bytes).is_ok_and(|frame| {
                frame.message_type() == MessageType::StateDelta
                    && frame.server_sequence() <= last_sequence
            })
        })
        .ok_or("missing original C17b delta for negative replay")?;
    let duplicate = original.clone();
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    runtime.block_on(async move {
        tokio::time::timeout(Duration::from_secs(30), async move {
            let (client, mut peer) = tokio::io::duplex(4 * 1024 * 1024);
            let (tail_written, tail_ready) = tokio::sync::oneshot::channel();
            let (duplicate_now, send_duplicate) = tokio::sync::oneshot::channel();
            let peer = tokio::spawn(async move {
                let bootstrap = read_frame(&mut peer).await?;
                assert_eq!(
                    decode_wire_envelope(&bootstrap)?.message_type(),
                    MessageType::ClientBootstrap
                );
                let mut commands = commands.into_iter();
                for frame in received {
                    if decode_wire_envelope(&frame)?.message_type() == MessageType::CommandResult {
                        let expected = commands.next().ok_or("uncorrelated live C17b reply")?;
                        loop {
                            let sent = read_frame(&mut peer).await?;
                            if decode_wire_envelope(&sent)?.message_type()
                                == MessageType::LivenessAck
                            {
                                continue;
                            }
                            assert_eq!(sent, expected, "the shipped movement command changed");
                            break;
                        }
                    }
                    write_frame(&mut peer, &frame).await?;
                }
                assert!(commands.next().is_none());
                tail_written
                    .send(())
                    .map_err(|_| "C17b tail receiver ended")?;
                send_duplicate.await?;
                write_frame(&mut peer, &duplicate).await?;
                // Keep the connection open so a generic EOF cannot satisfy the duplicate check.
                loop {
                    match read_frame(&mut peer).await {
                        Ok(frame) => assert_eq!(
                            decode_wire_envelope(&frame)?.message_type(),
                            MessageType::LivenessAck
                        ),
                        Err(oteryn_session::SessionError::Io(error))
                            if error.kind() == std::io::ErrorKind::UnexpectedEof =>
                        {
                            break;
                        }
                        Err(error) => return Err(error.into()),
                    }
                }
                Ok::<(), BoxError>(())
            });
            let mut session = Session::admit(
                client,
                Admission {
                    appearance_items: None,
                    character_id: CharacterId::decode(&character)?,
                    schema_revision,
                    admission_material: b"c17b-live-capture",
                    client_build_id: "c17b-live-replay",
                    supported_capabilities: CLIENT_SUPPORTED_CAPABILITIES,
                    deadline: Duration::from_secs(5),
                },
            )
            .await?;
            assert_eq!(
                session.join_snapshot().game_session_id.as_bytes(),
                accepted_session.as_slice()
            );
            let mut view = PlayView::from_join(session.join_snapshot())
                .and_then(|view| view.with_join_scene(&session))
                .map_err(|error| format!("{error:?}"))?;
            let (link, mut inbox, outbox) = play_channel();
            let mut held = Vec::new();
            publish(&mut session, &outbox, &mut held);
            for (index, direction) in directions.into_iter().enumerate() {
                view.arrow(direction);
                let direction = loop {
                    view.apply_session_delivery(&link)
                        .map_err(|end| format!("C17b movement delivery ended: {end:?}"))?;
                    view.pump_chronological_input(&link)
                        .map_err(|end| format!("C17b movement dispatch ended: {end:?}"))?;
                    match inbox.try_recv() {
                        Ok(PlayCommand::Step(direction)) => break direction,
                        Ok(other) => {
                            return Err(format!("unexpected C17b UI command: {other:?}").into());
                        }
                        Err(tokio::sync::mpsc::error::TryRecvError::Empty) => {
                            tokio::time::sleep(Duration::from_millis(5)).await;
                        }
                        Err(error) => return Err(error.into()),
                    }
                };
                dispatch_step(&mut session, &outbox, &mut held, direction).await?;
                view.apply_session_delivery(&link)
                    .map_err(|end| format!("C17b movement ended: {end:?}"))?;
                let receipt = view.step_receipt().ok_or("C17b missing step receipt")?;
                assert_eq!(receipt.reply_count, index as u64 + 1);
                assert!(receipt.accepted && receipt.moved);
                assert_eq!(
                    (receipt.command_id, receipt.result_server_sequence),
                    results[index]
                );
            }
            tail_ready.await?;
            while session.last_server_sequence() < last_sequence {
                session.serve(Duration::from_millis(5)).await?;
                publish(&mut session, &outbox, &mut held);
                view.apply_session_delivery(&link)
                    .map_err(|end| format!("C17b visibility ended: {end:?}"))?;
            }
            assert_eq!(session.last_server_sequence(), last_sequence);
            assert!(view.scene().has_rendered_actor_label(target));
            duplicate_now
                .send(())
                .map_err(|_| "C17b duplicate sender closed")?;
            let result = session.serve(Duration::from_secs(1)).await;
            assert!(
                matches!(
                    result,
                    Err(oteryn_session::SessionError::ServerSequenceMismatch { .. })
                ),
                "{result:?}"
            );
            assert!(view.scene().has_rendered_actor_label(target));
            drop(session);
            peer.await??;
            Ok::<(), BoxError>(())
        })
        .await?
    })
}

#[ignore = "requires a fresh C17b client capture"]
#[test]
fn e2e_c17b_invisibility_keeps_player_visible_and_rejects_duplicate_frame() -> Result<(), BoxError>
{
    let directory =
        std::env::var_os("E2E_ALL_CAPTURE_DIR").ok_or("missing C17b live capture directory")?;
    replay_live(std::path::Path::new(&directory))
}
