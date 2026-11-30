//! Replay the live S18 exchanges through the shipped chat composer, Session and transcript.
use super::*;
use oteryn_client_ui::chat::{self as client_chat, ChatPanel, ComposerMode, ConsoleTab, Mode};
use oteryn_dev_client::native_session::{Admission, JoinSnapshot, read_frame};
use oteryn_dev_client::{ChatDisposition, ChatIntent, ChatLine, ChatSpeechMode, SessionEvent};
use oteryn_protocol_oteryn::{
    MessageType, chat::ChatSpeaker, decode_command_result, decode_wire_envelope,
};

fn value<'a>(text: &'a str, key: &str) -> TestResult<&'a str> {
    text.lines()
        .find_map(|line| line.strip_prefix(&format!("{key}=")))
        .ok_or_else(|| format!("expected line {key} absent").into())
}

fn read_bound(root: &Path, file: &str, binding: &str) -> TestResult<Vec<u8>> {
    let bytes = std::fs::read(root.join(file))?;
    bytes
        .strip_prefix(binding.as_bytes())
        .filter(|payload| !payload.is_empty())
        .map(<[u8]>::to_vec)
        .ok_or_else(|| format!("{file}: capture run/head mismatch or empty payload").into())
}

async fn verify_envelopes(
    mut wire: &[u8],
    session: &str,
    envelopes: &[serde_json::Value],
) -> TestResult {
    for captured in envelopes {
        let frame = read_frame(&mut wire).await?;
        let envelope = decode_wire_envelope(&frame)?;
        let (command_id, status) = if envelope.message_type() == MessageType::CommandResult {
            let result = decode_command_result(envelope.payload())?;
            (Some(result.command_id), Some(result.status as u32))
        } else {
            (None, None)
        };
        let expected = serde_json::json!({
            "command_id": command_id,
            "game_session_id": session,
            "payload": envelope.payload(),
            "server_sequence": envelope.server_sequence(),
            "status": status,
        });
        if captured != &expected {
            return Err(format!(
                "S18 envelope disagrees with original frame at sequence {}",
                envelope.server_sequence()
            )
            .into());
        }
    }
    if !wire.is_empty() {
        return Err("S18 capture omits an original server frame".into());
    }
    Ok(())
}

fn check_rendered_lines(panel: &ChatPanel, expected: &[ChatLine]) -> TestResult {
    let expected_text: Vec<_> = expected
        .iter()
        .map(|line| {
            let ChatLine::Local {
                speaker_name,
                mode,
                text,
                ..
            } = line
            else {
                return Err("S18 expected only local lines");
            };
            Ok(format!("[{mode:?}] {speaker_name}: {text}"))
        })
        .collect::<Result<_, _>>()?;
    let rendered = client_chat::panel_text(panel);
    let rendered: Vec<_> = rendered
        .lines()
        .filter(|line| line.starts_with('['))
        .collect();
    assert_eq!(rendered, expected_text);
    Ok(())
}

async fn replay(
    capture: &[u8],
    expected: &[ChatLine],
    envelopes: &[serde_json::Value],
) -> TestResult<(JoinSnapshot, ActorPosition)> {
    let mut capture = capture.splitn(3, |&byte| byte == b'\n');
    let provenance = capture.next().ok_or("S18 missing command provenance")?;
    let sent_hex = capture.next().ok_or("S18 missing client wire capture")?;
    let wire = capture.next().ok_or("S18 missing server wire capture")?;
    if sent_hex.is_empty() || sent_hex.len() % 2 != 0 || wire.is_empty() {
        return Err("S18 empty or malformed wire capture".into());
    }
    let sent: Vec<u8> = sent_hex
        .chunks_exact(2)
        .map(|digits| Ok(u8::from_str_radix(std::str::from_utf8(digits)?, 16)?))
        .collect::<TestResult<_>>()?;
    let commands = harness_support::captured_client_commands(&sent).await?;
    if commands.is_empty() {
        return Err("S18 no captured client commands".into());
    }
    let mut claims = std::str::from_utf8(provenance)?.split_ascii_whitespace();
    let claimed_session = claims.next().ok_or("S18 recording missing game session")?;
    let character = claims
        .next()
        .ok_or("S18 recording missing character identity")?;
    if character.len() != 32 || !character.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err("S18 invalid recorded character identity".into());
    }
    let mut character_id = [0; 16];
    for (index, byte) in character_id.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&character[index * 2..index * 2 + 2], 16)?;
    }

    harness_support::replay_production_path(
        wire,
        &sent,
        Admission {
            appearance_items: None,
            schema_revision: 1,
            character_id: oteryn_dev_client::native_session::CharacterId::decode(&character_id)?,
            admission_material: b"offline-replay",
            client_build_id: "oteryn-dev-client/world-qualification",
            supported_capabilities: oteryn_dev_client::CLIENT_SUPPORTED_CAPABILITIES,
            deadline: Duration::from_secs(5),
        },
        async |session| {
            let joined = session.join_snapshot().clone();
            let actual_session: String = joined
                .game_session_id
                .as_bytes()
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect();
            if claimed_session != actual_session {
                return Err("S18 recorded game session mismatch".into());
            }
            let session_uuid = format!(
                "{}-{}-{}-{}-{}",
                &actual_session[..8],
                &actual_session[8..12],
                &actual_session[12..16],
                &actual_session[16..20],
                &actual_session[20..],
            );
            verify_envelopes(wire, &session_uuid, envelopes).await?;
            assert!(
                session
                    .chat_log()
                    .ok_or("S18 chat snapshot absent")?
                    .is_empty()
            );
            let mut panel = ChatPanel {
                open: true,
                selected: session
                    .selected_capabilities()
                    .contains(&oteryn_protocol_oteryn::chat::CAPABILITY_CHAT_V1),
                ..ChatPanel::default()
            };
            panel.console.mode = ComposerMode::On;
            panel.console.tab = ConsoleTab::Local;
            panel.console.presentation.mode_labels = true;
            let mut seen = 0;
            for (index, frame) in commands.iter().enumerate() {
                let envelope = decode_wire_envelope(frame)?;
                let command = envelope.client_command(envelope.connection_generation())?;
                let last = index + 1 == commands.len();
                let (id, sequence) = match command.command_type {
                    oteryn_protocol_oteryn::logout::COMMAND_TYPE_LOGOUT_INTENT if last => {
                        let outcome = session.logout().await?;
                        assert_eq!(
                            outcome.result,
                            Some(oteryn_protocol_oteryn::logout::LogoutResult::Accepted)
                        );
                        session.drain_through_logout(outcome).await?;
                        (outcome.command_id, outcome.result_server_sequence)
                    }
                    oteryn_protocol_oteryn::world_spatial::COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT
                        if !last =>
                    {
                        let direction =
                            oteryn_protocol_oteryn::world_spatial::decode_step_intent_selected(
                                session.selected_capabilities(),
                                command.payload,
                            )
                            .map_err(|error| format!("S18 invalid recorded step: {error:?}"))?;
                        let outcome = session.step(direction).await?;
                        assert_eq!(outcome.status, CommandStatus::Accepted);
                        assert_eq!(outcome.disposition, StepDisposition::Moved);
                        (outcome.command_id, outcome.result_server_sequence)
                    }
                    oteryn_protocol_oteryn::chat::COMMAND_TYPE_CHAT_INTENT if !last => {
                        let intent =
                            oteryn_protocol_oteryn::chat::decode_chat_intent(command.payload)
                                .map_err(|error| format!("S18 invalid recorded chat: {error:?}"))?;
                        let ChatIntent::Say { mode, text } = intent else {
                            return Err("S18 capture must send public say or whisper".into());
                        };
                        let mode = match mode {
                            ChatSpeechMode::Say => Mode::Say,
                            ChatSpeechMode::Whisper => Mode::Whisper,
                            _ => return Err("S18 capture must send public say or whisper".into()),
                        };
                        panel.text = text;
                        let intent = client_chat::request(&mut panel, mode, "")
                            .ok_or("S18 composer refused the recorded input")?;
                        panel.console.sent();
                        let outcome = session.chat(&intent).await?;
                        client_chat::apply_result(&mut panel, &outcome);
                        assert!(!panel.pending);
                        assert_eq!(panel.feedback, None);
                        assert_eq!(outcome.status, CommandStatus::Accepted);
                        assert_eq!(outcome.disposition, ChatDisposition::Ok);
                        (outcome.command_id, outcome.result_server_sequence)
                    }
                    other => {
                        return Err(
                            format!("S18 unexpected command {other} at index {index}").into()
                        );
                    }
                };
                let receipt = format!("{id}:{sequence}");
                assert_eq!(id, command.command_id);
                assert_eq!(claims.next(), Some(receipt.as_str()));
                for event in session.take_events() {
                    if let SessionEvent::ChatLine(applied) = event {
                        assert_eq!(
                            applied.base_revision.checked_add(1),
                            Some(applied.new_revision)
                        );
                        assert_eq!(expected.get(seen), Some(&applied.value), "S18 line {seen}");
                        seen += 1;
                    }
                }
                let log = session.chat_log().ok_or("S18 chat log absent")?;
                oteryn_client_ui::chat_public_channels::replace_state(
                    &mut panel,
                    log.rooms(),
                    log.lines().cloned().collect(),
                );
                check_rendered_lines(&panel, &expected[..seen])?;
            }
            assert!(claims.next().is_none());
            assert!(session.take_duplicate_outcomes().is_empty());
            assert_eq!(seen, expected.len(), "S18 recorded chat line count");
            assert!(
                session
                    .chat_log()
                    .ok_or("S18 chat log absent")?
                    .lines()
                    .eq(expected)
            );
            Ok((joined, session.world_spatial().actor_position))
        },
    )
    .await
}

#[test]
#[ignore = "live qualification replay"]
fn e2e_s18_say_and_whisper_echo_replay() -> Result<(), String> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| replay_capture().map_err(|error| error.to_string()))
        .map_err(|error| error.to_string())?
        .join()
        .map_err(|_| "S18 replay thread failed".to_owned())?
}

fn replay_capture() -> TestResult {
    let root =
        std::env::var_os("E2E_ALL_CAPTURE_DIR").ok_or("S18 live capture directory required")?;
    let root = Path::new(&root);
    let run = root
        .file_name()
        .and_then(std::ffi::OsStr::to_str)
        .filter(|name| name.starts_with("row-captures.") && name.len() == 19)
        .ok_or("S18 replay requires a fresh cloud capture directory")?;
    let checkout = std::process::Command::new("git")
        .args(["rev-parse", "HEAD"])
        .output()?;
    if !checkout.status.success() {
        return Err("S18 replay head unavailable".into());
    }
    let head = String::from_utf8(checkout.stdout)?;
    let binding = format!("{} {run}\n", head.trim());
    let metadata = String::from_utf8(read_bound(root, "s18-expected.txt", &binding)?)?;
    let identity = value(&metadata, "speaker")?;
    if identity.len() != 32 || !identity.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err("S18 capture speaker must be a 16-byte identity".into());
    }
    let mut bytes = [0; 16];
    for (index, byte) in bytes.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&identity[index * 2..index * 2 + 2], 16)?;
    }
    let speaker = ChatSpeaker {
        identity: bytes,
        generation: value(&metadata, "generation")?.parse()?,
    };
    let position = ActorPosition {
        x: value(&metadata, "x")?.parse()?,
        y: value(&metadata, "y")?.parse()?,
        floor: value(&metadata, "floor")?.parse()?,
    };
    let name = value(&metadata, "name")?;
    assert_eq!(name, "Packet Two");
    let line = |mode, text: String, position| ChatLine::Local {
        speaker,
        speaker_name: name.into(),
        mode,
        text,
        position,
    };
    let mut speaker_lines = Vec::new();
    let mut listener_lines = Vec::new();
    for label in [
        "near",
        "near-cardinal",
        "boundary-whisper-two",
        "boundary-whisper-two-x",
        "boundary-whisper-two-y",
        "boundary-north",
        "outside-north",
        "boundary-west",
        "outside-west",
        "boundary-south",
        "outside-south",
        "boundary-east",
        "outside-east",
        "boundary-diagonal",
        "outside-corner-x",
        "outside-corner-y",
        "other-floor",
        "adjacent-other-floor",
    ] {
        let (dx, dy) = match label {
            "boundary-whisper-two-x" => (1, 0),
            "boundary-whisper-two-y" => (-1, 0),
            "adjacent-other-floor" => (7, 3),
            "boundary-north" => (1, -1),
            "boundary-south" => (1, 1),
            "boundary-west" => (0, 1),
            "boundary-east" => (0, 2),
            "boundary-diagonal" => (0, -1),
            "outside-corner-x" => (-1, -1),
            "outside-corner-y" => (0, -2),
            _ => (0, 0),
        };
        let at = ActorPosition {
            x: position.x + dx,
            y: position.y + dy,
            ..position
        };
        for (mode, suffix) in [
            (ChatSpeechMode::Say, "say"),
            (ChatSpeechMode::Whisper, "whisper"),
        ] {
            let text = format!("s18-{label}-{suffix}-{run}");
            speaker_lines.push(line(mode, text.clone(), at));
            if matches!(label, "near" | "near-cardinal") {
                listener_lines.push(line(mode, text, at));
            } else if label.starts_with("boundary-") {
                let heard = if mode == ChatSpeechMode::Whisper {
                    "pspsps".into()
                } else {
                    text
                };
                listener_lines.push(line(mode, heard, at));
            }
        }
    }
    let balcony_identity = value(&metadata, "balcony_speaker")?;
    if balcony_identity.len() != 32
        || !balcony_identity
            .bytes()
            .all(|byte| byte.is_ascii_hexdigit())
    {
        return Err("S18 balcony speaker must be a 16-byte identity".into());
    }
    let mut balcony_bytes = [0; 16];
    for (index, byte) in balcony_bytes.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&balcony_identity[index * 2..index * 2 + 2], 16)?;
    }
    let balcony_speaker = ChatSpeaker {
        identity: balcony_bytes,
        generation: value(&metadata, "balcony_generation")?.parse()?,
    };
    let balcony_position = ActorPosition {
        x: value(&metadata, "balcony_x")?.parse()?,
        y: value(&metadata, "balcony_y")?.parse()?,
        floor: value(&metadata, "balcony_floor")?.parse()?,
    };
    for label in ["below-floor", "adjacent-below-floor"] {
        for (mode, suffix) in [
            (ChatSpeechMode::Say, "say"),
            (ChatSpeechMode::Whisper, "whisper"),
        ] {
            listener_lines.push(ChatLine::Local {
                speaker: balcony_speaker,
                speaker_name: "Packet One".into(),
                mode,
                text: format!("s18-{label}-{suffix}-{run}"),
                position: balcony_position,
            });
        }
    }
    let speaker_landing = ActorPosition {
        x: position.x + 7,
        y: position.y + 3,
        ..position
    };
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    runtime.block_on(async {
        for (role, envelope_file, relog_file, expected, landing) in [
            (
                "speaker",
                "s18-speaker.json",
                "s18-speaker-relog.json",
                speaker_lines.as_slice(),
                speaker_landing,
            ),
            (
                "listener",
                "s18-listener.json",
                "s18-listener-relog.json",
                listener_lines.as_slice(),
                balcony_position,
            ),
        ] {
            let envelopes: Vec<serde_json::Value> =
                serde_json::from_slice(&std::fs::read(root.join(envelope_file))?)?;
            let relog_envelopes: Vec<serde_json::Value> =
                serde_json::from_slice(&std::fs::read(root.join(relog_file))?)?;
            let wire = read_bound(root, &format!("s18-{role}.wire"), &binding)?;
            let (initial, after) = replay(&wire, expected, &envelopes).await?;
            let relog = read_bound(root, &format!("s18-{role}-relog.wire"), &binding)?;
            let (fresh, _) = replay(&relog, &[], &relog_envelopes).await?;
            assert_ne!(initial.game_session_id, fresh.game_session_id);
            assert_eq!(after, landing, "{role} position at logout");
            assert_eq!(
                fresh.world_spatial.actor_position, landing,
                "{role} saved position"
            );
            assert_ne!(
                initial.world_spatial.actor_position, after,
                "{role} final position"
            );
        }
        Ok(())
    })
}
