//! Replay an entire live admission and logout exchange through the shipped play handler.
use super::*;
use crate::play::{PlayEvent, play_channel};
use oteryn_protocol_oteryn::{MessageType, attack, decode_wire_envelope, logout, world_spatial};
use oteryn_session::{Admission, CLIENT_SUPPORTED_CAPABILITIES, CharacterId, Session};
use tokio::io::DuplexStream;
use tokio::sync::mpsc;

type Result<T = ()> = std::result::Result<T, Box<dyn std::error::Error>>;

fn records(mut bytes: &[u8]) -> Result<Vec<(u8, &[u8])>> {
    let mut records = Vec::new();
    while !bytes.is_empty() {
        let (header, rest) = bytes
            .split_at_checked(5)
            .ok_or("truncated transcript header")?;
        let length = u32::from_be_bytes(header[1..].try_into()?) as usize;
        let (body, rest) = rest
            .split_at_checked(length)
            .ok_or("truncated transcript frame")?;
        records.push((header[0], body));
        bytes = rest;
    }
    Ok(records)
}

async fn replay_peer(
    mut peer: DuplexStream,
    records: &[(u8, &[u8])],
    ready: mpsc::UnboundedSender<u64>,
) -> Result {
    for &(direction, body) in records {
        match direction {
            b'B' => {
                let raw = oteryn_session::read_frame(&mut peer).await?;
                let envelope = decode_wire_envelope(&raw)?;
                assert_eq!(envelope.client_bootstrap()?.character_id.as_bytes(), body);
            }
            b'C' => {
                let envelope = decode_wire_envelope(body)?;
                if envelope.message_type() == MessageType::ClientCommand {
                    let command = envelope.client_command(envelope.connection_generation())?;
                    ready.send(command.command_id)?;
                }
                assert_eq!(
                    oteryn_session::read_frame(&mut peer).await?.as_slice(),
                    body
                );
            }
            b'S' => oteryn_session::write_frame(&mut peer, body).await?,
            _ => return Err("unknown transcript record direction".into()),
        }
    }
    Ok(())
}

#[tokio::test]
#[ignore = "requires the current live node-boot capture"]
async fn e2e_s15b_in_fight_logout_refusal_keeps_the_session_playing() -> Result {
    let root = std::path::PathBuf::from(
        std::env::var_os("E2E_ALL_CAPTURE_DIR").ok_or("S15b requires a live capture directory")?,
    );
    let manifest = std::fs::read_to_string(root.join("s15b-expected.txt"))?;
    let fields: Vec<_> = manifest.split_whitespace().collect();
    assert_eq!(fields.join(","), std::env::var("OTERYN_S15B_CAPTURE_KEY")?);
    let [
        session_id,
        refused_id,
        refused_sequence,
        accepted_id,
        accepted_sequence,
        retry,
    ] = fields.as_slice()
    else {
        return Err("invalid S15b capture manifest".into());
    };
    let refused_id = refused_id.parse::<u64>()?;
    let accepted_id = accepted_id.parse::<u64>()?;
    let refused_sequence = refused_sequence.parse::<u64>()?;
    let accepted_sequence = accepted_sequence.parse::<u64>()?;
    let retry_after_ms = retry.parse::<u32>()?;
    let bytes = std::fs::read(root.join("s15b-wire.bin"))?;
    let records = records(&bytes)?;
    let Some((b'B', character)) = records.first().copied() else {
        return Err("missing live bootstrap followed by admission".into());
    };
    let character_id = CharacterId::decode(character)?;
    let (transport, peer) = tokio::io::duplex(64 * 1024);
    let (ready, mut command_ready) = mpsc::unbounded_channel();
    tokio::time::timeout(Duration::from_secs(30), async {
        tokio::try_join!(replay_peer(peer, &records, ready), async {
            let mut session = Session::admit(
                transport,
                Admission {
                    appearance_items: None,
                    schema_revision: 1,
                    character_id,
                    admission_material: b"transcript-replay",
                    client_build_id: "oteryn-dev-client/world-qualification",
                    supported_capabilities: CLIENT_SUPPORTED_CAPABILITIES,
                    deadline: Duration::from_secs(3),
                },
            )
            .await?;
            assert_eq!(
                u128::from_be_bytes(*session.join_snapshot().game_session_id.as_bytes()),
                u128::from_str_radix(&session_id.replace('-', ""), 16)?
            );
            let (link, mut commands, outbox) = play_channel();
            let mut held = Vec::new();
            let mut logouts = 0;
            for &(direction, body) in &records {
                if direction != b'C' {
                    continue;
                }
                let envelope = decode_wire_envelope(body)?;
                if envelope.message_type() == MessageType::LivenessAck {
                    continue;
                }
                // Service the recorded probes and pushes until the peer reaches this request.
                let command = envelope.client_command(envelope.connection_generation())?;
                loop {
                    match command_ready.try_recv() {
                        Ok(id) => {
                            assert_eq!(id, command.command_id);
                            break;
                        }
                        Err(mpsc::error::TryRecvError::Empty) => {
                            session.service_liveness(Duration::from_millis(5)).await?;
                        }
                        Err(error) => return Err(error.into()),
                    }
                }
                assert_eq!(session.next_command_id(), command.command_id);
                match command.command_type {
                    world_spatial::COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT => {
                        let direction = world_spatial::decode_step_intent_selected(
                            session.selected_capabilities(),
                            command.payload,
                        )
                        .map_err(|error| format!("invalid captured STEP: {error:?}"))?;
                        assert_eq!(
                            session.step(direction).await?.disposition,
                            world_spatial::StepDisposition::Moved,
                        );
                    }
                    attack::COMMAND_TYPE_ATTACK_TARGET_INTENT => {
                        let target = attack::decode_attack_target_intent(command.payload)
                            .map_err(|error| format!("invalid captured attack: {error:?}"))?;
                        assert_eq!(
                            session.attack_target(target.as_ref()).await?.disposition,
                            attack::AttackIntentDisposition::Ok
                        );
                    }
                    logout::COMMAND_TYPE_LOGOUT_INTENT => {
                        link.request_logout();
                        assert!(matches!(commands.try_recv()?, PlayCommand::Logout));
                        let terminal = handle_logout(&mut session, &outbox, &mut held).await?;
                        assert!(commands.try_recv().is_err());
                        let expected = match logouts {
                            0 => (false, refused_id, refused_sequence),
                            1 => (true, accepted_id, accepted_sequence),
                            _ => return Err("unexpected extra logout".into()),
                        };
                        assert_eq!(
                            (terminal, command.command_id, session.last_server_sequence()),
                            expected
                        );
                        let event = std::iter::from_fn(|| link.poll()).find(|event| {
                            matches!(event, PlayEvent::LoggedOut | PlayEvent::LogoutRefused(_))
                        });
                        if terminal {
                            assert!(matches!(event, Some(PlayEvent::LoggedOut)));
                        } else {
                            assert!(matches!(event,
                                Some(PlayEvent::LogoutRefused(Some(LogoutResult::InFight {
                                    retry_after_ms: observed,
                                }))) if observed == retry_after_ms
                            ));
                        }
                        logouts += 1;
                    }
                    _ => return Err("unsupported client command in S15b transcript".into()),
                }
                session.take_events();
            }
            assert_eq!(logouts, 2);
            session
                .expect_logout_transport_end(Duration::from_secs(3))
                .await?;
            Ok(())
        })?;
        Ok::<_, Box<dyn std::error::Error>>(())
    })
    .await??;
    Ok(())
}
