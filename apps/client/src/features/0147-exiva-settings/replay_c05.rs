use super::*;
use oteryn_client_ui::exiva_settings::{PlayerList, panel_text};

type Expectation = (u8, [u8; 16], String);

fn parse_expected(text: &str) -> Result<Expectation, Box<dyn std::error::Error>> {
    let mut modes = None;
    let mut player = None;
    for line in text.lines() {
        if let Some(value) = line.strip_prefix("modes=") {
            modes = Some(value.parse::<u8>()?);
        } else if let Some(value) = line.strip_prefix("player=") {
            player = value.split_once(' ');
        }
    }
    let (hex, name) = player.ok_or("expected player absent")?;
    let mut id = [0_u8; 16];
    for (at, byte) in id.iter_mut().enumerate() {
        *byte = u8::from_str_radix(hex.get(at * 2..at * 2 + 2).ok_or("short player id")?, 16)?;
    }
    Ok((modes.ok_or("expected modes absent")?, id, name.to_owned()))
}

#[test]
#[ignore = "requires C05 live captures and the admission session from the qualification row"]
fn e2e_c05_replays_exiva_mode_change_and_player_list() -> Result<(), Box<dyn std::error::Error>> {
    let path = std::env::var_os("E2E_ALL_CAPTURE_DIR").ok_or("missing C05 capture directory")?;
    let expected_session = std::env::var("OTERYN_C05_REPLAY_SESSION")?;
    let path = std::path::Path::new(&path);
    replay_cast(path)?;
    let expected = std::fs::read_to_string(path.join("c05-expected.txt"))?;
    let session = expected
        .lines()
        .find_map(|line| line.strip_prefix("session="));
    if session != Some(expected_session.as_str()) {
        return Err("C05 capture belongs to another session".into());
    }
    let sequences = expected
        .lines()
        .find_map(|line| line.strip_prefix("sequences="));
    let expected_sequences = std::env::var("OTERYN_C05_REPLAY_SEQUENCES")?;
    if sequences != Some(expected_sequences.as_str()) {
        return Err("C05 capture sequences differ from the live List results".into());
    }
    let (modes, id, name) = parse_expected(&expected)?;
    let (link, mut commands, outbox) = crate::play::play_channel();
    outbox.exiva_initialize(true);
    let ids = expected_sequences
        .split(',')
        .map(|pair| {
            let (command, sequence) = pair
                .split_once(':')
                .ok_or("missing command sequence pair")?;
            Ok::<_, Box<dyn std::error::Error>>((command.parse::<u64>()?, sequence.parse::<u64>()?))
        })
        .collect::<Result<Vec<_>, _>>()?;
    use sha2::{Digest, Sha256};
    let hashes = std::env::var("OTERYN_C05_REPLAY_HASHES")?;
    let hashes = hashes.split(',').collect::<Vec<_>>();
    if ids.len() != 8
        || hashes.len() != 8
        || ids
            .windows(2)
            .any(|pair| pair[0].0 >= pair[1].0 || pair[0].1 >= pair[1].1)
    {
        return Err("C05 replay requires eight ordered live edit and list receipts".into());
    }
    let mut add = vec![6];
    add.extend(name.as_bytes());
    let runtime = oteryn_client_runtime::ClientRuntime::new()?;
    for (index, (file, edit, modes, populated)) in [
        ("c05-mixed-modes.bin", vec![0, 21], 21, false),
        ("c05-mixed-list.bin", add.clone(), 21, true),
        ("c05-modes.bin", vec![0, modes], modes, false),
        ("c05-list.bin", add, modes, true),
    ]
    .into_iter()
    .enumerate()
    {
        let read_receipt = |file: &str, receipt_index: usize| {
            let wire = std::fs::read(path.join(file))?;
            let digest = Sha256::digest(&wire)
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect::<String>();
            if digest != hashes[receipt_index] {
                return Err(format!("C05 capture changed after receipt: {file}").into());
            }
            let decoded = oteryn_protocol_oteryn::decode_command_result(&wire)?;
            let (command_id, sequence) = ids[receipt_index];
            assert_eq!(decoded.command_id, command_id);
            assert_eq!(decoded.status, oteryn_session::CommandStatus::Accepted);
            Ok::<_, Box<dyn std::error::Error>>(oteryn_session::GatedCommandResult {
                command_id,
                status: decoded.status,
                server_sequence: sequence,
                payload: decoded.payload.to_vec(),
            })
        };
        let edit_result = read_receipt(&format!("c05-edit-{index}.bin"), index * 2)?;
        assert_eq!(edit_result.payload, [1]);
        let list_result = read_receipt(file, index * 2 + 1)?;
        let mut peer = ReplayPeer {
            settings: [(edit.clone(), edit_result), (vec![5], list_result)].into(),
            ..Default::default()
        };
        link.exiva_request(edit.clone());
        let crate::combat_input::PlayCommand::Exiva(payload) = commands.try_recv()? else {
            return Err("C05 settings input emitted the wrong command".into());
        };
        assert_eq!(payload, edit);
        assert!(commands.try_recv().is_err());
        runtime.block_on(outbox.exiva_run(&mut peer, &payload))??;
        assert!(
            peer.settings.is_empty(),
            "C05 accepted edit skipped its List refresh"
        );
        let mailbox = lock(&outbox.0);
        assert!(!mailbox.exiva.pending);
        assert!(mailbox.exiva.error.is_none());
        let players = if populated {
            vec![(id, name.clone())]
        } else {
            vec![]
        };
        let expected_text = if populated {
            format!("Exiva allow list (1/100)\r\n{name}")
        } else {
            "Exiva allow list (0/100)\r\n".to_owned()
        };
        assert_eq!(mailbox.exiva.list, Some(PlayerList { modes, players }));
        assert_eq!(panel_text(&mailbox.exiva), expected_text);
    }
    let authoritative = lock(&outbox.0).exiva.list.clone();
    for payload in [vec![0], vec![2, 0xe0, 0]] {
        link.exiva_request(vec![5]);
        assert!(
            matches!(commands.try_recv()?, crate::combat_input::PlayCommand::Exiva(request) if request == [5])
        );
        {
            let mailbox = lock(&outbox.0);
            assert!(mailbox.exiva.pending);
            assert!(
                mailbox.exiva.error.is_none(),
                "C05 malformed reply must start without a stale error"
            );
        }
        outbox.exiva_result(&oteryn_session::GatedCommandResult {
            command_id: 0,
            status: oteryn_session::CommandStatus::Accepted,
            server_sequence: 0,
            payload,
        });
        let mailbox = lock(&outbox.0);
        assert_eq!(mailbox.exiva.list, authoritative);
        assert!(!mailbox.exiva.pending);
        assert!(mailbox.exiva.error.is_some());
    }
    Ok(())
}

fn replay_cast(path: &std::path::Path) -> Result<(), Box<dyn std::error::Error>> {
    use crate::play::feature_local_spell_action_bar::view::BarAction;
    use oteryn_input_actions::{ButtonState, KeyCode, Modifier, Modifiers, NormalizedInputEvent};
    use oteryn_protocol_oteryn as wire;
    use sha2::{Digest, Sha256};

    let hashes = std::env::var("OTERYN_C05_CAST_HASHES")?;
    let hashes = hashes.split(',').collect::<Vec<_>>();
    if hashes.len() != 5 {
        return Err("C05 requires five cast digests".into());
    }
    let frames = [
        "c05-cast-command.bin",
        "c05-cast-result.bin",
        "c05-cast-line.bin",
        "c05-chat-rooms.bin",
        "c05-cast-cooldown.bin",
    ]
    .into_iter()
    .zip(hashes)
    .map(|(file, hash)| {
        let bytes = std::fs::read(path.join(file))?;
        let actual: String = Sha256::digest(&bytes)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        if (file != "c05-chat-rooms.bin" && bytes.is_empty()) || actual != hash {
            return Err(format!("C05 invalid cast capture: {file}").into());
        }
        Ok::<_, Box<dyn std::error::Error>>(bytes)
    })
    .collect::<Result<Vec<_>, _>>()?;
    let [command, result, line, rooms, cooldown] = frames.as_slice() else {
        return Err("C05 missing captured cast".into());
    };
    let sequence = std::env::var("OTERYN_C05_CAST_SEQUENCES")?
        .split(':')
        .map(str::parse::<u64>)
        .collect::<Result<Vec<_>, _>>()?;
    let [
        command_id,
        result_sequence,
        line_sequence,
        cooldown_sequence,
    ] = sequence.as_slice()
    else {
        return Err("C05 invalid cast sequence metadata".into());
    };
    assert!(line_sequence > result_sequence && cooldown_sequence > result_sequence);
    let selected = std::env::var("OTERYN_C05_CAST_CAPABILITIES")?
        .split(',')
        .map(str::parse::<u32>)
        .collect::<Result<Vec<_>, _>>()?;
    let target = std::env::var("OTERYN_C05_CAST_TARGET")?;
    let (link, commands, outbox) = crate::play::play_channel();
    outbox.chat_initialize(true);
    assert!(link.assign_bar_action(
        0,
        BarAction::Text {
            text: format!("exiva \"{target}\""),
            send_automatically: true,
        },
    ));
    assert!(link.bind_action_key(0, "SUPER+ALT+F12"));
    assert!(link.custom_hotkeys_input(&[NormalizedInputEvent::Key {
        code: KeyCode::new(69)?,
        state: ButtonState::Pressed,
        modifiers: Modifiers::one(Modifier::Super).with(Modifier::Alt),
        repeat: false,
    }]));
    let envelope = wire::decode_wire_envelope(command)?;
    let generation = envelope.connection_generation();
    let live = envelope.client_command(generation)?;
    assert_eq!(live.command_id, *command_id);
    assert_eq!(live.command_type, wire::chat::COMMAND_TYPE_CHAT_INTENT);
    let command_value = wire::ClientCommandValue {
        command_id: *command_id,
        command_type: wire::chat::COMMAND_TYPE_CHAT_INTENT,
        payload: live.payload,
    };
    let encoded = if let Some(session) = envelope.client_command_session_id()? {
        let session: &[u8; 16] = session.try_into()?;
        let expected = std::env::var("OTERYN_C05_CAST_SESSION")?.replace('-', "");
        assert_eq!(
            session
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect::<String>(),
            expected
        );
        wire::encode_client_command_for_session(generation, &command_value, session)?
    } else {
        wire::encode_client_command(generation, &command_value)?
    };
    assert_eq!(
        &encoded, command,
        "C05 production input changed the live command bytes"
    );

    let decoded = wire::decode_command_result(result)?;
    assert_eq!(decoded.command_id, *command_id);
    assert_eq!(decoded.status, wire::CommandStatus::Accepted);
    let result =
        wire::chat::decode_chat_intent_result(decoded.payload).map_err(|e| format!("{e:?}"))?;
    assert_eq!(result.disposition, wire::chat::ChatDisposition::Ok);
    let outcome = oteryn_session::ChatOutcome {
        command_id: decoded.command_id,
        status: decoded.status,
        disposition: result.disposition,
        wait_seconds: result.wait_seconds,
        result_server_sequence: *result_sequence,
    };
    let feedback = oteryn_session::decode_captured_chat_line(line, &selected)?;
    let expected = format!("{target} is standing next to you.");
    assert_eq!(
        feedback,
        wire::chat::ChatLine::Private {
            speaker_name: "Game".into(),
            text: expected.clone()
        }
    );
    let rooms = wire::chat::decode_chat_rooms(rooms).map_err(|e| format!("{e:?}"))?;
    let event = oteryn_session::decode_captured_cooldown(*cooldown_sequence, cooldown)?;
    let oteryn_session::SessionEvent::ActorCooldowns(delta) = &event else {
        return Err("C05 captured the wrong cooldown domain".into());
    };
    let expected_cooldowns = delta.value.clone();
    use oteryn_session::ActorCooldownKind::{Group, Spell};
    assert!(
        expected_cooldowns
            .entries
            .iter()
            .any(|entry| entry.kind == Group && entry.id == 3)
    );
    let spell_ids: Vec<_> = expected_cooldowns
        .entries
        .iter()
        .filter(|entry| entry.kind == Spell)
        .map(|entry| entry.id)
        .collect();
    let [spell_id] = spell_ids.as_slice() else {
        return Err("C05 expected exactly one active spell cooldown".into());
    };
    let reader = outbox.clone();
    let (idle, reached_idle) = tokio::sync::oneshot::channel();
    let peer = ReplayPeer {
        cooldown: Some(event),
        idle: Some(idle),
        chat: Some((live.payload.to_vec(), outcome, rooms, feedback)),
        ..Default::default()
    };
    // Observe the first idle boundary without ending the session. Disconnect
    // would clear the action bar, and serving further traffic could hide a
    // missing publication in the command branch.
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            let runtime = oteryn_client_runtime::ClientRuntime::new()?;
            runtime.block_on(async {
                tokio::select! {
                    idle = reached_idle => idle.expect("C05 replay peer stopped before idle"),
                    () = crate::play::run_session(peer, commands, outbox) => {
                        panic!("C05 session ended before the post-command idle boundary");
                    }
                }
            })?;
            Ok::<(), Box<dyn std::error::Error + Send + Sync>>(())
        })?
        .join()
        .map_err(|_| "C05 chat driver panicked")?
        .map_err(|error| error.to_string())?;
    assert!(oteryn_client_ui::chat::panel_text(&link.chat_panel()).contains(&expected));
    assert_eq!(
        lock(&reader.0).spell_bar.bar.cooldowns.as_ref(),
        Some(&expected_cooldowns),
        "C05 live cooldown delta did not reach the action bar"
    );
    let icons = link.cooldown_bar_icons();
    assert!(icons.iter().any(|icon| icon.group
        && icon.id == 3
        && icon.label == "Support"
        && icon.remaining_ms > 0));
    assert!(
        icons
            .iter()
            .any(|icon| !icon.group && icon.id == *spell_id && icon.remaining_ms > 0)
    );
    Ok(())
}

#[derive(Default)]
struct ReplayPeer {
    settings: std::collections::VecDeque<(Vec<u8>, oteryn_session::GatedCommandResult)>,
    chat: Option<(
        Vec<u8>,
        oteryn_session::ChatOutcome,
        oteryn_session::ChatRoomSet,
        oteryn_session::ChatLine,
    )>,
    published_chat: Option<(oteryn_session::ChatRoomSet, oteryn_session::ChatLine)>,
    cooldown: Option<oteryn_session::SessionEvent>,
    idle: Option<tokio::sync::oneshot::Sender<()>>,
}

impl crate::play::Stepper for ReplayPeer {
    async fn exiva(
        &mut self,
        payload: &[u8],
    ) -> Result<oteryn_session::GatedCommandResult, oteryn_session::SessionError> {
        let (expected, result) = self
            .settings
            .pop_front()
            .ok_or(oteryn_session::SessionError::SessionUnusable)?;
        assert_eq!(payload, expected);
        Ok(result)
    }

    async fn chat_public(
        &mut self,
        intent: &oteryn_session::ChatIntent,
    ) -> Result<oteryn_session::ChatOutcome, oteryn_session::SessionError> {
        let (expected, outcome, rooms, line) = self
            .chat
            .take()
            .ok_or(oteryn_session::SessionError::SessionUnusable)?;
        let encoded = oteryn_protocol_oteryn::chat::encode_chat_intent(intent)
            .map_err(|_| oteryn_session::SessionError::SessionUnusable)?;
        assert_eq!(
            encoded, expected,
            "C05 production hotkey encoded different live cast bytes"
        );
        self.published_chat = Some((rooms, line));
        Ok(outcome)
    }

    fn chat_public_selected(&self) -> bool {
        true
    }

    fn chat_state(&self) -> Option<(oteryn_session::ChatRoomSet, Vec<oteryn_session::ChatLine>)> {
        self.published_chat
            .clone()
            .map(|(rooms, line)| (rooms, vec![line]))
    }

    async fn step(
        &mut self,
        _: oteryn_session::StepDirection,
    ) -> Result<oteryn_session::StepOutcome, oteryn_session::SessionError> {
        Err(oteryn_session::SessionError::SessionUnusable)
    }
    async fn serve(&mut self, _: std::time::Duration) -> Result<(), oteryn_session::SessionError> {
        if let Some(idle) = self.idle.take() {
            let _ = idle.send(());
        }
        std::future::pending().await
    }
    fn drain(&mut self) -> Vec<oteryn_session::SessionEvent> {
        if self.published_chat.is_some() {
            self.cooldown.take().into_iter().collect()
        } else {
            Vec::new()
        }
    }
    async fn combat(
        &mut self,
        _: crate::combat_input::CombatCommand,
    ) -> Result<crate::combat_input::CombatReport, oteryn_session::SessionError> {
        Err(oteryn_session::SessionError::SessionUnusable)
    }
    async fn logout(
        &mut self,
    ) -> Result<Option<oteryn_session::LogoutResult>, oteryn_session::SessionError> {
        Err(oteryn_session::SessionError::SessionUnusable)
    }
}
