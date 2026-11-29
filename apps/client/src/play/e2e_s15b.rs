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
            let session = Session::admit(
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
            let (link, commands, outbox) = play_channel();
            let selected = session.selected_capabilities().to_vec();
            let modal = super::super::feature_0450_server_modal::protocol::Driver::new(false);
            let drive = async {
                let mut expected_logouts = [
                    (refused_id, refused_sequence, false),
                    (accepted_id, accepted_sequence, true),
                ]
                .into_iter();
                let mut step_after_refusal = false;
                let mut refused = false;
                let mut expected_target = [true, false].into_iter();
                for &(direction, body) in &records {
                    if direction != b'C' {
                        continue;
                    }
                    let envelope = decode_wire_envelope(body)?;
                    if envelope.message_type() == MessageType::LivenessAck {
                        continue;
                    }
                    let command = envelope.client_command(envelope.connection_generation())?;
                    assert_eq!(command_ready.recv().await, Some(command.command_id));
                    match command.command_type {
                        world_spatial::COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT => {
                            let direction = world_spatial::decode_step_intent_selected(
                                &selected,
                                command.payload,
                            )
                            .map_err(|error| format!("invalid captured STEP: {error:?}"))?;
                            use crate::input::StepDir;
                            use world_spatial::StepDirection;
                            link.request(match direction {
                                StepDirection::North => StepDir::North,
                                StepDirection::East => StepDir::East,
                                StepDirection::South => StepDir::South,
                                StepDirection::West => StepDir::West,
                                _ => return Err("unexpected non-cardinal S15b STEP".into()),
                            });
                            step_after_refusal |= refused;
                        }
                        attack::COMMAND_TYPE_ATTACK_TARGET_INTENT => {
                            use crate::combat_input::{CombatCommand, CombatReport};
                            let target = attack::decode_attack_target_intent(command.payload)
                                .map_err(|error| {
                                    format!("invalid captured ATTACK_TARGET: {error:?}")
                                })?;
                            assert_eq!(Some(target.is_some()), expected_target.next());
                            let disposition = oteryn_session::AttackIntentDisposition::Ok;
                            let expected = if let Some(target) = target {
                                crate::play::feature_0011_world_interaction::input::send_attack(
                                    &link, target,
                                );
                                CombatReport::Attack(disposition)
                            } else {
                                link.request_combat(CombatCommand::Stop);
                                CombatReport::Stop(disposition)
                            };
                            loop {
                                match link.poll() {
                                    Some(PlayEvent::Combat(report)) => {
                                        assert_eq!(report, expected);
                                        break;
                                    }
                                    Some(PlayEvent::Ended(_)) => {
                                        return Err(
                                            "shipped loop ended during attack command".into()
                                        );
                                    }
                                    Some(_) => {}
                                    None => tokio::time::sleep(Duration::from_millis(1)).await,
                                }
                            }
                        }
                        logout::COMMAND_TYPE_LOGOUT_INTENT => {
                            let (id, sequence, terminal) =
                                expected_logouts.next().ok_or("extra LOGOUT")?;
                            assert_eq!(command.command_id, id);
                            assert!(records.iter().any(|&(direction, raw)| {
                                direction == b'S'
                                    && decode_wire_envelope(raw).ok().is_some_and(|reply| {
                                        reply.message_type() == MessageType::CommandResult
                                            && reply.server_sequence() == sequence
                                            && oteryn_protocol_oteryn::decode_command_result(
                                                reply.payload(),
                                            )
                                            .is_ok_and(|result| result.command_id == id)
                                    })
                            }));
                            link.request_logout();
                            loop {
                                match link.poll() {
                                    Some(PlayEvent::LoggedOut) if terminal => {
                                        assert!(step_after_refusal);
                                        break;
                                    }
                                    Some(PlayEvent::LogoutRefused(Some(
                                        LogoutResult::InFight {
                                            retry_after_ms: observed,
                                        },
                                    ))) if !terminal && observed == retry_after_ms => {
                                        refused = true;
                                        break;
                                    }
                                    Some(
                                        PlayEvent::LoggedOut
                                        | PlayEvent::LogoutRefused(_)
                                        | PlayEvent::Ended(_),
                                    ) => {
                                        return Err(
                                            "shipped loop produced the wrong logout outcome".into(),
                                        );
                                    }
                                    Some(_) => {}
                                    None => tokio::time::sleep(Duration::from_millis(1)).await,
                                }
                            }
                        }
                        _ => return Err("unsupported client command in S15b transcript".into()),
                    }
                }
                assert!(expected_logouts.next().is_none());
                assert!(expected_target.next().is_none());
                Ok::<_, Box<dyn std::error::Error>>(())
            };
            // Drive the same command loop and loop-exit branches as the shipped client.
            // Optional UI polling is outside the recorded logout and movement interaction.
            tokio::try_join!(
                async {
                    run_session_command_loop(session, commands, outbox, modal, false).await;
                    Ok::<_, Box<dyn std::error::Error>>(())
                },
                drive,
            )?;
            Ok(())
        })?;
        Ok::<_, Box<dyn std::error::Error>>(())
    })
    .await??;
    Ok(())
}
