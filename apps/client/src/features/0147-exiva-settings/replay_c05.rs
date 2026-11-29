use super::*;
use oteryn_client_ui::exiva_settings::PlayerList;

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
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| replay_live_capture().map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "C05 replay thread panicked")?
        .map_err(Into::into)
}

fn replay_live_capture() -> Result<(), Box<dyn std::error::Error>> {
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
    let (link, commands, outbox) = crate::play::play_channel();
    use crate::play::feature_0115_mail::view::form::FeatureForm;
    let form = FeatureForm::all()
        .iter()
        .copied()
        .find(|form| form.title(&link) == "Exiva permissions")
        .ok_or("C05 Exiva form not registered")?;
    let mut add = vec![6];
    add.extend(name.as_bytes());
    let mut remove = vec![2];
    remove.extend(id);
    let actions = [
        (3, vec![], vec![0, 31], 31, false),
        (1, vec![name.clone()], add.clone(), 31, true),
        (2, vec![String::new(), "1".to_owned()], remove, 31, false),
        (3, vec![], vec![0, 30], 30, false),
        (5, vec![], vec![0, 26], 26, false),
        (6, vec![], vec![0, 18], 18, false),
        (7, vec![], vec![0, 2], 2, false),
        (1, vec![name.clone()], add, 2, true),
    ];
    if modes != 2
        || ids.len() != 1 + actions.len() * 2
        || hashes.len() != ids.len()
        || ids
            .windows(2)
            .any(|pair| pair[0].0.checked_add(1) != Some(pair[1].0) || pair[0].1 >= pair[1].1)
    {
        return Err("C05 replay requires every ordered live edit and list receipt".into());
    }
    let requests = [vec![5]].into_iter().chain(
        actions
            .iter()
            .flat_map(|action| [action.2.clone(), vec![5]]),
    );
    let settings = requests
        .zip(ids)
        .zip(hashes)
        .enumerate()
        .map(
            |(index, ((request, (command_id, server_sequence)), hash))| {
                let wire = std::fs::read(path.join(format!("c05-settings-{index}.bin")))?;
                let digest = Sha256::digest(&wire)
                    .iter()
                    .map(|byte| format!("{byte:02x}"))
                    .collect::<String>();
                if digest != hash {
                    return Err(format!("C05 capture changed after receipt {index}").into());
                }
                let decoded = oteryn_protocol_oteryn::decode_command_result(&wire)?;
                assert_eq!(decoded.command_id, command_id);
                assert_eq!(decoded.status, oteryn_session::CommandStatus::Accepted);
                if request != [5] {
                    assert_eq!(decoded.payload, [1]);
                }
                Ok::<_, Box<dyn std::error::Error>>((
                    request,
                    oteryn_session::GatedCommandResult {
                        command_id,
                        server_sequence,
                        status: decoded.status,
                        payload: decoded.payload.to_vec(),
                    },
                ))
            },
        )
        .collect::<Result<_, _>>()?;
    let runtime = oteryn_client_runtime::ClientRuntime::new()?;
    let (progress, mut progress_rx) = tokio::sync::mpsc::unbounded_channel();
    let peer = ReplayPeer {
        settings,
        settings_progress: Some(progress),
        ..Default::default()
    };
    runtime.block_on(async {
        tokio::select! {
            result = tokio::time::timeout(std::time::Duration::from_secs(5), async {
                use oteryn_input_actions::{ButtonState, KeyCode, Modifier, Modifiers, NormalizedInputEvent};
                assert_eq!(progress_rx.recv().await, Some(0));
                assert!(link.exiva_input(&[NormalizedInputEvent::Key {
                    code: KeyCode::new(8)?, state: ButtonState::Pressed,
                    modifiers: Modifiers::one(Modifier::Control), repeat: false,
                }]));
                assert_eq!(progress_rx.recv().await, Some(1));
                assert_eq!(link.exiva_panel().list, Some(PlayerList { modes: 30, players: vec![] }));
                for (index, (button, fields, _, modes, populated)) in actions.into_iter().enumerate() {
                    link.feature_form_submit(form, button, fields);
                    assert_eq!(progress_rx.recv().await, Some(3 + index * 2),
                        "C05 native edit or first List refresh was skipped");
                    let panel = link.exiva_panel();
                    assert!(panel.open && !panel.pending && panel.error.is_none());
                    let players = if populated { vec![(id, name.clone())] } else { vec![] };
                    assert_eq!(panel.list, Some(PlayerList { modes, players }));
                    let mut expected = if populated { format!("1. {name}\n") } else { String::new() };
                    for (bit, label) in ["Allow everyone", "Allow player list", "Allow own guild", "Allow own party", "Allow VIP list"].into_iter().enumerate() {
                        let mark = if modes & (1 << bit) != 0 { "[x]" } else { "[ ]" };
                        expected.push_str(&format!("{mark} {label}\n"));
                    }
                    expected.push_str(&if populated {
                        format!("Exiva allow list (1/100)\r\n{name}")
                    } else {
                        "Exiva allow list (0/100)\r\n".to_owned()
                    });
                    assert_eq!(link.feature_form_view(form).text, expected);
                }
                Ok::<(), Box<dyn std::error::Error>>(())
            }) => result?,
            () = crate::play::run_session(peer, commands, outbox) => Err("C05 settings session ended before final render".into()),
        }
    })??;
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
        "c05-chat-baseline.bin",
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
        if (file != "c05-chat-baseline.bin" && bytes.is_empty()) || actual != hash {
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
    assert!(
        line_sequence > result_sequence
            && *cooldown_sequence > 0
            && cooldown_sequence != result_sequence
    );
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
    let encoded = match (
        std::env::var("OTERYN_C05_CAST_SCOPED")?.as_str(),
        envelope.client_command_session_id()?,
    ) {
        ("1", Some(session)) => {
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
        }
        ("0", None) => wire::encode_client_command(generation, &command_value)?,
        _ => return Err("C05 cast envelope differs from the live session framing".into()),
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
    let rooms = match std::env::var("OTERYN_C05_CHAT_SNAPSHOT_TYPE")?.parse::<u32>()? {
        wire::chat::SNAPSHOT_TYPE_CHAT_V1 => wire::chat::decode_chat_rooms(rooms)
            .map_err(|error| format!("C05 chat snapshot: {error:?}"))?,
        wire::chat::guild_room::SNAPSHOT_TYPE_GUILD_CHAT_V1 => {
            wire::chat::guild_room::decode_snapshot(rooms)
                .map_err(|error| format!("C05 guild chat snapshot: {error:?}"))?
                .rooms
        }
        _ => return Err("C05 unknown chat snapshot type".into()),
    };
    let event = oteryn_session::decode_captured_cooldown(*cooldown_sequence, cooldown)?;
    let oteryn_session::SessionEvent::ActorCooldowns(delta) = &event else {
        return Err("C05 captured the wrong cooldown domain".into());
    };
    let received = delta.value.received_at;
    let expected_cooldowns = delta.value.value.clone();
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
    let expected_line = feedback.clone();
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
    let runtime = oteryn_client_runtime::ClientRuntime::new()?;
    runtime.block_on(drive_to_idle(peer, commands, outbox, reached_idle))??;
    let panel = link.chat_panel();
    assert_eq!(panel.lines.as_slice(), [expected_line]);
    let rendered = oteryn_client_ui::chat::panel_text(&panel);
    assert_eq!(
        rendered
            .lines()
            .filter(|line| { *line == format!("[Private] Game: {expected}") })
            .count(),
        1
    );
    assert_eq!(
        lock(&reader.0).spell_bar.bar.last_cooldown_observation(),
        Some(&expected_cooldowns),
        "C05 live cooldown delta did not reach the action bar"
    );
    let start = received.elapsed().as_millis();
    let icons = link.cooldown_bar_icons();
    let end = received.elapsed().as_millis();
    let [group, spell] = icons.as_slice() else {
        return Err(format!("C05 expected exactly two cooldown icons, got {icons:?}").into());
    };
    assert_eq!(
        (group.group, group.id, group.label.as_str()),
        (true, 3, "Support")
    );
    assert_eq!(
        (spell.group, spell.id, spell.label.as_str()),
        (false, *spell_id, format!("Spell {spell_id}").as_str())
    );
    let [first, second] = expected_cooldowns.entries.as_slice() else {
        return Err("C05 expected exactly two live cooldown entries".into());
    };
    assert_eq!(first.expires_at_ms, second.expires_at_ms);
    let duration = first
        .expires_at_ms
        .checked_sub(expected_cooldowns.server_now_ms)
        .ok_or("C05 captured an expired cooldown")?;
    let elapsed = duration
        .checked_sub(group.remaining_ms)
        .ok_or("C05 rendered more time than the server granted")?;
    assert!((start..=end).contains(&u128::from(elapsed)));
    assert!(group.remaining_ms > 0);
    assert_eq!(spell.remaining_ms, group.remaining_ms);
    let overlay = u128::from(group.remaining_ms) * 1000 / u128::from(duration);
    assert_eq!(u128::from(group.overlay_per_mille), overlay);
    assert_eq!(u128::from(spell.overlay_per_mille), overlay);
    Ok(())
}

async fn drive_to_idle(
    peer: ReplayPeer,
    commands: tokio::sync::mpsc::UnboundedReceiver<crate::combat_input::PlayCommand>,
    outbox: crate::play::Outbox,
    reached_idle: tokio::sync::oneshot::Receiver<()>,
) -> Result<(), &'static str> {
    tokio::select! {
        idle = reached_idle => idle.map_err(|_| "C05 replay peer stopped before idle"),
        () = crate::play::run_session(peer, commands, outbox) => {
            Err("C05 session ended before the post-command idle boundary")
        }
    }
}

#[derive(Default)]
struct ReplayPeer {
    settings: std::collections::VecDeque<(Vec<u8>, oteryn_session::GatedCommandResult)>,
    settings_progress: Option<tokio::sync::mpsc::UnboundedSender<usize>>,
    settings_consumed: usize,
    settings_reported: Option<usize>,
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
    fn exiva_selected(&self) -> bool {
        !self.settings.is_empty()
    }

    fn feature_selected(&self, capability: u32) -> bool {
        capability == oteryn_session::CAPABILITY_CHAT_V1 && self.chat.is_some()
    }

    async fn exiva(
        &mut self,
        payload: &[u8],
    ) -> Result<oteryn_session::GatedCommandResult, oteryn_session::SessionError> {
        let (expected, result) = self
            .settings
            .pop_front()
            .ok_or(oteryn_session::SessionError::SessionUnusable)?;
        assert_eq!(payload, expected);
        self.settings_consumed += 1;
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
    async fn serve(
        &mut self,
        duration: std::time::Duration,
    ) -> Result<(), oteryn_session::SessionError> {
        if let Some(progress) = &self.settings_progress {
            if self.settings_reported != Some(self.settings_consumed) {
                let _ = progress.send(self.settings_consumed);
                self.settings_reported = Some(self.settings_consumed);
            }
            tokio::time::sleep(duration).await;
            return Ok(());
        }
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
