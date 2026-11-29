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
    let outbox = Outbox(Default::default());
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
    let [
        mixed_empty,
        mixed_populated,
        whitelist_empty,
        whitelist_populated,
    ] = ids.as_slice()
    else {
        return Err("C05 replay requires four live list receipts".into());
    };
    use sha2::{Digest, Sha256};
    let hashes = std::env::var("OTERYN_C05_REPLAY_HASHES")?;
    let hashes = hashes.split(',').collect::<Vec<_>>();
    if hashes.len() != 4 {
        return Err("C05 requires four capture digests".into());
    }
    for ((file, (command_id, sequence), modes, populated), expected_hash) in [
        ("c05-mixed-modes.bin", *mixed_empty, 21, false),
        ("c05-mixed-list.bin", *mixed_populated, 21, true),
        ("c05-modes.bin", *whitelist_empty, modes, false),
        ("c05-list.bin", *whitelist_populated, modes, true),
    ]
    .into_iter()
    .zip(hashes)
    {
        let wire = std::fs::read(path.join(file))?;
        if Sha256::digest(&wire)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>()
            != expected_hash
        {
            return Err(format!("C05 capture changed after receipt: {file}").into());
        }
        let decoded = oteryn_protocol_oteryn::decode_command_result(&wire)?;
        assert_eq!(decoded.command_id, command_id);
        assert_eq!(decoded.status, oteryn_session::CommandStatus::Accepted);
        let result = oteryn_session::GatedCommandResult {
            command_id: decoded.command_id,
            status: decoded.status,
            server_sequence: sequence,
            payload: decoded.payload.to_vec(),
        };
        lock(&outbox.0).exiva.pending = true;
        outbox.exiva_result(&result);
        let mailbox = lock(&outbox.0);
        assert!(!mailbox.exiva.pending);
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
        outbox.exiva_result(&oteryn_session::GatedCommandResult {
            command_id: 0,
            status: oteryn_session::CommandStatus::Accepted,
            server_sequence: 0,
            payload,
        });
        let mailbox = lock(&outbox.0);
        assert_eq!(mailbox.exiva.list, authoritative);
        assert!(mailbox.exiva.error.is_some());
    }
    Ok(())
}

fn replay_cast(path: &std::path::Path) -> Result<(), Box<dyn std::error::Error>> {
    use crate::combat_input::PlayCommand;
    use crate::play::feature_local_spell_action_bar::view::BarAction;
    use oteryn_input_actions::{ButtonState, KeyCode, Modifier, Modifiers, NormalizedInputEvent};
    use oteryn_protocol_oteryn as wire;
    use sha2::{Digest, Sha256};

    let hashes = std::env::var("OTERYN_C05_CAST_HASHES")?;
    let hashes = hashes.split(',').collect::<Vec<_>>();
    if hashes.len() != 4 {
        return Err("C05 requires four cast digests".into());
    }
    let frames = [
        "c05-cast-command.bin",
        "c05-cast-result.bin",
        "c05-cast-line.bin",
        "c05-chat-rooms.bin",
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
    let [command, result, line, rooms] = frames.as_slice() else {
        return Err("C05 missing captured cast".into());
    };
    let sequence = std::env::var("OTERYN_C05_CAST_SEQUENCES")?
        .split(':')
        .map(str::parse::<u64>)
        .collect::<Result<Vec<_>, _>>()?;
    let [command_id, result_sequence, line_sequence] = sequence.as_slice() else {
        return Err("C05 invalid cast sequence metadata".into());
    };
    assert!(line_sequence > result_sequence);
    let selected = std::env::var("OTERYN_C05_CAST_CAPABILITIES")?
        .split(',')
        .map(str::parse::<u32>)
        .collect::<Result<Vec<_>, _>>()?;
    let target = std::env::var("OTERYN_C05_CAST_TARGET")?;
    let (link, mut commands, outbox) = crate::play::play_channel();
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
    let PlayCommand::ChatPublic(intent) = commands.try_recv()? else {
        return Err("C05 Exiva slot did not emit the public chat command".into());
    };
    assert!(commands.try_recv().is_err());
    let envelope = wire::decode_wire_envelope(command)?;
    let generation = envelope.connection_generation();
    let live = envelope.client_command(generation)?;
    assert_eq!(live.command_id, *command_id);
    assert_eq!(live.command_type, wire::chat::COMMAND_TYPE_CHAT_INTENT);
    let payload = wire::chat::encode_chat_intent(&intent).map_err(|e| format!("{e:?}"))?;
    let command_value = wire::ClientCommandValue {
        command_id: *command_id,
        command_type: wire::chat::COMMAND_TYPE_CHAT_INTENT,
        payload: &payload,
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
    outbox.chat_result(
        &intent,
        &oteryn_session::ChatOutcome {
            command_id: decoded.command_id,
            status: decoded.status,
            disposition: result.disposition,
            wait_seconds: result.wait_seconds,
            result_server_sequence: *result_sequence,
        },
    );
    let feedback = oteryn_session::decode_captured_chat_line(line, &selected)?;
    let expected = format!("{target} is standing next to you.");
    assert_eq!(
        feedback,
        wire::chat::ChatLine::Private {
            speaker_name: "Game".into(),
            text: expected.clone()
        }
    );
    outbox.chat_public_state(
        wire::chat::decode_chat_rooms(rooms).map_err(|e| format!("{e:?}"))?,
        vec![feedback],
    );
    assert!(oteryn_client_ui::chat::panel_text(&link.chat_panel()).contains(&expected));
    Ok(())
}
