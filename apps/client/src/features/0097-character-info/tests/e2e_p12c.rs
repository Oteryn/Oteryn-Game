//! P12c replay: server CHARACTER_INFO replies (full and paged QuerySelf, then the refused
//! QueryVisible of another character) driven through the production input and reply handlers.
use super::*;
use crate::combat_input::PlayCommand;
use crate::play::feature_0097_character_info::input::edit;
use crate::play::feature_0097_character_info::view::character_info_form;
use crate::play::mailbox::Mailbox;
use oteryn_client_runtime::raw_feature::{CommandStatus, GatedCommandResult};

type Error = Box<dyn std::error::Error>;

const AUTHORIZATION_DENIED: [u8; 1] =
    [oteryn_protocol_oteryn::character_info::CharacterInfoRefusal::AuthorizationDenied as u8];

struct Captured {
    query: GatedCommandResult,
    paged: GatedCommandResult,
    exhausted: GatedCommandResult,
    refused: GatedCommandResult,
    allowed: GatedCommandResult,
    durable: GatedCommandResult,
    expected: String,
}

/// A CHARACTER-INFO-1 reply for the reducer unit tests.
fn reply(values: [i64; 8], deaths: u16, kills: u16) -> Vec<u8> {
    let mut bytes = vec![0];
    for value in values {
        bytes.extend(value.to_le_bytes());
    }
    bytes.extend(deaths.to_le_bytes());
    bytes.extend(kills.to_le_bytes());
    bytes.extend([0, 0]);
    bytes
}

fn fixture() -> Captured {
    Captured {
        query: result(CommandStatus::Accepted, &reply([37, 120_500, 4, 6, 12, 3, 1, 0], 3, 0)),
        paged: result(CommandStatus::Accepted, &reply([37, 120_500, 4, 6, 12, 3, 1, 0], 1, 0)),
        exhausted: result(CommandStatus::Accepted, &reply([37, 120_500, 4, 6, 12, 3, 1, 0], 0, 0)),
        refused: result(CommandStatus::Rejected, &AUTHORIZATION_DENIED),
        allowed: result(CommandStatus::Accepted, &reply([1, 0, 0, 0, 15, 0, 0, 0], 0, 0)),
        durable: result(CommandStatus::Accepted, &reply([37, 120_500, 4, 6, 12, 3, 1, 0], 3, 0)),
        expected: "query=values=37,120500,4,6,12,3,1,0|deaths=3|kills=0\npaged=values=37,120500,4,6,12,3,1,0|deaths=1|kills=0\nexhausted=values=37,120500,4,6,12,3,1,0|deaths=0|kills=0\nvisible_target=0123456789abcdef0123456789abcdef\nrefused_status=Rejected\nvisible=values=1,0,0,0,15,0,0,0|deaths=0|kills=0\n".into(),
    }
}

#[derive(serde::Deserialize)]
struct LiveCapture {
    session: String,
    relog_session: String,
    frames: [LiveFrame; 6],
    expected: String,
}

#[derive(serde::Deserialize)]
struct LiveFrame {
    session: String,
    #[serde(default)]
    wire: Vec<u8>,
    command_id: u64,
    server_sequence: u64,
    status: String,
    payload: Vec<u8>,
}

impl LiveFrame {
    fn into_result(self, status: CommandStatus) -> Result<GatedCommandResult, Error> {
        if !self.wire.is_empty() {
            use oteryn_protocol_oteryn::{
                Direction, MessageType, decode_command_result, decode_wire_envelope,
            };
            let envelope = decode_wire_envelope(&self.wire)
                .map_err(|error| format!("invalid captured Character Info envelope: {error:?}"))?;
            envelope
                .validate(Direction::ServerToClient, true)
                .map_err(|error| {
                    format!("invalid captured Character Info envelope fields: {error:?}")
                })?;
            let result = decode_command_result(envelope.payload())
                .map_err(|error| format!("invalid captured Character Info result: {error:?}"))?;
            if envelope.message_type() != MessageType::CommandResult
                || envelope.server_sequence() != self.server_sequence
                || result.error_code != 0
                || result.command_id != self.command_id
                || result.payload != self.payload
                || format!("{:?}", result.status) != self.status
            {
                return Err("P12c raw command result disagrees with capture metadata".into());
            }
        }
        if self.status != format!("{status:?}") || self.command_id == 0 || self.server_sequence == 0
        {
            return Err("unexpected live P12c command result".into());
        }
        Ok(GatedCommandResult {
            command_id: self.command_id,
            server_sequence: self.server_sequence,
            status,
            payload: self.payload,
        })
    }
}

fn captured(bytes: &[u8], session: &str) -> Result<Captured, Error> {
    let capture: LiveCapture = serde_json::from_slice(bytes)?;
    if capture.frames.iter().any(|frame| frame.wire.is_empty()) {
        return Err("P12c live replay requires the original wire envelopes".into());
    }
    if capture.frames[..5]
        .iter()
        .any(|frame| frame.session != session)
        || capture.frames[5].session != capture.relog_session
    {
        return Err("P12c reply belongs to a different session".into());
    }
    validated_capture(capture, session)
}

fn validated_capture(capture: LiveCapture, session: &str) -> Result<Captured, Error> {
    if session.is_empty()
        || session != capture.session
        || capture.relog_session.is_empty()
        || capture.relog_session == session
    {
        return Err("P12c capture session mismatch".into());
    }
    let [query, paged, exhausted, refused, allowed, durable] = capture.frames;
    if query.command_id.checked_add(1) != Some(paged.command_id)
        || paged.command_id.checked_add(1) != Some(exhausted.command_id)
        || exhausted.command_id.checked_add(1) != Some(refused.command_id)
        || refused.command_id.checked_add(2) != Some(allowed.command_id)
        || !(query.server_sequence < paged.server_sequence
            && paged.server_sequence < exhausted.server_sequence
            && exhausted.server_sequence < refused.server_sequence
            && refused.server_sequence < allowed.server_sequence)
        || refused.payload != AUTHORIZATION_DENIED
    {
        return Err("P12c capture has invalid ordering or disclosed foreign data".into());
    }
    Ok(Captured {
        query: query.into_result(CommandStatus::Accepted)?,
        paged: paged.into_result(CommandStatus::Accepted)?,
        exhausted: exhausted.into_result(CommandStatus::Accepted)?,
        refused: refused.into_result(CommandStatus::Rejected)?,
        allowed: allowed.into_result(CommandStatus::Accepted)?,
        durable: durable.into_result(CommandStatus::Accepted)?,
        expected: capture.expected,
    })
}

fn value<'a>(expected: &'a str, key: &str) -> Result<&'a str, Error> {
    expected
        .lines()
        .find_map(|line| line.strip_prefix(&format!("{key}=")))
        .ok_or_else(|| format!("expected capture line {key} absent").into())
}

/// The summary text the player must see for a `values=..|deaths=..|kills=..` capture entry.
fn visible(entry: &str) -> Result<String, Error> {
    let [values, deaths, kills]: [&str; 3] = entry
        .split('|')
        .collect::<Vec<_>>()
        .try_into()
        .map_err(|_| "capture summary fields")?;
    let v: Vec<&str> = values.trim_start_matches("values=").split(',').collect();
    Ok(format!(
        "Level {} | Experience {}\r\nAchievements {} | Appearances {}\r\nInventory {} | Depot {} | Stash {} | Inbox {}\r\nPage deaths {} | PvP kills {}\r\nTitles: \r\nSelected: None",
        v[0],
        v[1],
        v[2],
        v[3],
        v[4],
        v[5],
        v[6],
        v[7],
        deaths.trim_start_matches("deaths="),
        kills.trim_start_matches("kills=")
    ))
}

fn pend(panel: &mut Panel, intent: Intent) -> Result<FeatureCommand, Error> {
    let mut mailbox = Mailbox::default();
    mailbox.properties.character_info = std::mem::take(panel);
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    let form = character_info_form();
    let action = match intent {
        Intent::Query => 0,
        Intent::Visible => 1,
        _ => return Err("Unexpected Character Info replay action".into()),
    };
    let fields = mailbox.properties.character_info.fields.to_vec();
    (form.set_open)(&mut mailbox, true);
    (form.submit)(&mut mailbox, &tx, action, fields);
    *panel = mailbox.properties.character_info;
    match rx.try_recv()? {
        PlayCommand::Feature(command) => Ok(command),
        _ => Err("Character Info submitted an unexpected command".into()),
    }
}

fn deliver(panel: &mut Panel, command: &FeatureCommand, result: &GatedCommandResult) {
    use crate::play::mailbox::{Outbox, SharedMailbox, lock};

    let mailbox = SharedMailbox::default();
    lock(&mailbox).properties.character_info = std::mem::take(panel);
    Outbox(mailbox.clone()).properties_result(command, result);
    *panel = std::mem::take(&mut lock(&mailbox).properties.character_info);
}

fn assert_rendered(panel: &Panel, summary: &str, feedback: &str) {
    let mut mailbox = Mailbox::default();
    mailbox.properties.character_info = panel.clone();
    let form = character_info_form();
    let (open, pending, _, rendered) = (form.snapshot)(&mailbox);
    assert!(open);
    assert!(!pending);
    assert_eq!(
        rendered,
        format!("Character information\r\n{summary}\r\n{feedback}")
    );
}

fn result(status: CommandStatus, payload: &[u8]) -> GatedCommandResult {
    GatedCommandResult {
        command_id: 1,
        status,
        server_sequence: 1,
        payload: payload.to_vec(),
    }
}

#[test]
#[ignore = "requires a fresh wire capture from the live P12c row"]
fn e2e_p12c_replays_paged_summary_and_refused_visible_query() -> Result<(), Error> {
    use sha2::{Digest, Sha256};
    use std::io::Write as _;

    let path = std::env::var_os("E2E_ALL_CAPTURE_DIR")
        .ok_or("P12c live replay requires a capture directory")?;
    let path = std::path::Path::new(&path);
    let session = std::env::var("E2E_P12C_CAPTURE_SESSION")?;
    let bytes = std::fs::read(path.join("p12c-capture.json"))?;
    let digest: String = Sha256::digest(&bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    if digest != std::env::var("E2E_P12C_CAPTURE_SHA256")? {
        return Err("P12c capture differs from the live row publication".into());
    }
    replay(captured(&bytes, &session)?)?;
    let mut proof = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path.join("p12c-replay.sha256"))?;
    writeln!(proof, "{digest}")?;
    proof.sync_all()?;
    Ok(())
}

#[test]
fn p12c_unit_fixture_exercises_the_reducer() -> Result<(), Error> {
    replay(fixture())
}

#[test]
fn p12c_replay_rejects_a_capture_from_another_session() {
    let frame = |command_id| LiveFrame {
        session: String::new(),
        wire: Vec::new(),
        command_id,
        server_sequence: command_id,
        status: if command_id == 4 {
            "Rejected"
        } else {
            "Accepted"
        }
        .into(),
        payload: Vec::new(),
    };
    let capture = LiveCapture {
        session: "old-session".into(),
        relog_session: "later-session".into(),
        frames: [frame(1), frame(2), frame(3), frame(4), frame(6), frame(1)],
        expected: fixture().expected,
    };
    assert!(validated_capture(capture, "current-session").is_err());
}

#[test]
fn p12c_replay_rejects_missing_or_wrong_refusal_code() {
    let frame = |command_id, status: &str, payload| LiveFrame {
        session: String::new(),
        wire: Vec::new(),
        command_id,
        server_sequence: command_id,
        status: status.into(),
        payload,
    };
    for payload in [Vec::new(), vec![u8::MAX], AUTHORIZATION_DENIED.to_vec()] {
        let expected_pass = payload == AUTHORIZATION_DENIED;
        let capture = LiveCapture {
            session: "current-session".into(),
            relog_session: "later-session".into(),
            frames: [
                frame(1, "Accepted", vec![]),
                frame(2, "Accepted", vec![]),
                frame(3, "Accepted", vec![]),
                frame(4, "Rejected", payload),
                frame(6, "Accepted", vec![]),
                frame(1, "Accepted", vec![]),
            ],
            expected: fixture().expected,
        };
        assert_eq!(
            validated_capture(capture, "current-session").is_ok(),
            expected_pass
        );
    }
}

#[test]
fn p12c_replay_rejects_a_page_that_leaves_the_previous_summary() {
    let mut capture = fixture();
    capture.paged.payload[0] = u8::MAX;
    assert!(std::panic::catch_unwind(|| replay(capture)).is_err());
}

#[test]
fn p12c_replay_rejects_repeated_first_page_and_blanket_foreign_denial() {
    let mut repeated = fixture();
    repeated.paged = repeated.query.clone();
    assert!(std::panic::catch_unwind(|| replay(repeated)).is_err());

    let mut denied = fixture();
    denied.allowed = denied.refused.clone();
    assert!(std::panic::catch_unwind(|| replay(denied)).is_err());
}

fn replay(captured: Captured) -> Result<(), Error> {
    let e = captured.expected.as_str();
    let mut panel = Panel {
        selected: true,
        ..Panel::default()
    };

    let query = pend(&mut panel, Intent::Query)?;
    assert_eq!(query.payload, [0, 0, 0, 50]);
    deliver(&mut panel, &query, &captured.query);
    assert_eq!(panel.feedback, "Character information updated");
    let full = visible(value(e, "query")?)?;
    assert_rendered(&panel, &full, "Character information updated");

    edit(&mut panel, 0, "1".into());
    edit(&mut panel, 1, "1".into());
    let paged = pend(&mut panel, Intent::Query)?;
    assert_eq!(paged.payload, [0, 1, 0, 1]);
    deliver(&mut panel, &paged, &captured.paged);
    let confirmed = visible(value(e, "paged")?)?;
    assert_eq!(panel.feedback, "Character information updated");
    assert_ne!(confirmed, full);
    assert_rendered(&panel, &confirmed, "Character information updated");

    edit(&mut panel, 0, "3".into());
    let exhausted_query = pend(&mut panel, Intent::Query)?;
    assert_eq!(exhausted_query.payload, [0, 3, 0, 1]);
    deliver(&mut panel, &exhausted_query, &captured.exhausted);
    let exhausted = visible(value(e, "exhausted")?)?;
    assert_eq!(panel.feedback, "Character information updated");
    assert_ne!(exhausted, confirmed);
    assert_rendered(&panel, &exhausted, "Character information updated");

    // Another character's summary is refused without consent: typed denial, summary unchanged.
    edit(&mut panel, 0, "0".into());
    edit(&mut panel, 2, value(e, "visible_target")?.to_owned());
    let visible_query = pend(&mut panel, Intent::Visible)?;
    let mut expected_payload = vec![1];
    for at in 0..16 {
        expected_payload.push(u8::from_str_radix(
            &value(e, "visible_target")?[at * 2..at * 2 + 2],
            16,
        )?);
    }
    expected_payload.extend([0, 0, 1]);
    assert_eq!(visible_query.payload, expected_payload);
    assert_eq!(value(e, "refused_status")?, "Rejected");
    assert_eq!(captured.refused.payload, AUTHORIZATION_DENIED);
    deliver(&mut panel, &visible_query, &captured.refused);
    assert_eq!(panel.feedback, "The server refused the request");
    assert_rendered(&panel, &exhausted, "The server refused the request");

    let consented = pend(&mut panel, Intent::Visible)?;
    assert_eq!(consented.payload, visible_query.payload);
    deliver(&mut panel, &consented, &captured.allowed);
    assert_eq!(panel.feedback, "Character information updated");
    let foreign = visible(value(e, "visible")?)?;
    assert_ne!(foreign, full);
    assert_ne!(foreign, confirmed);
    assert_rendered(&panel, &foreign, "Character information updated");

    let mut fresh = Panel {
        selected: true,
        ..Panel::default()
    };
    let relogged = pend(&mut fresh, Intent::Query)?;
    deliver(&mut fresh, &relogged, &captured.durable);
    assert_eq!(fresh.feedback, "Character information updated");
    assert_rendered(&fresh, &full, "Character information updated");

    Ok(())
}

#[test]
fn p12c_replay_rejects_ignored_offset() {
    let mut capture = fixture();
    capture.exhausted = capture.paged.clone();
    assert!(std::panic::catch_unwind(|| replay(capture)).is_err());
}

#[test]
fn p12c_reducer_rejects_history_over_the_requested_limit() -> Result<(), Error> {
    let captured = fixture();
    let mut panel = Panel {
        selected: true,
        ..Panel::default()
    };
    let query = pend(&mut panel, Intent::Query)?;
    deliver(&mut panel, &query, &captured.query);
    let previous = panel.summary.clone();
    assert_eq!(panel.feedback, "Character information updated");

    edit(&mut panel, 1, "1".into());
    let paged = pend(&mut panel, Intent::Query)?;
    let mut over_limit = captured.paged;
    over_limit.payload[65..67].copy_from_slice(&2_u16.to_le_bytes());
    deliver(&mut panel, &paged, &over_limit);
    assert_eq!(panel.feedback, "Invalid character information reply");
    assert_eq!(panel.summary, previous);
    Ok(())
}

#[test]
fn p12c_live_envelope_rejects_zero_generation_with_matching_metadata() -> Result<(), Error> {
    use oteryn_protocol_oteryn::{encode_command_result, read_varint};

    let payload = fixture().paged.payload;
    let wire = encode_command_result(1, 2, 2, CommandStatus::Accepted, &payload)
        .map_err(|err| format!("{err:?}"))?;
    let frame = |wire| LiveFrame {
        session: String::new(),
        wire,
        command_id: 2,
        server_sequence: 2,
        status: "Accepted".into(),
        payload: payload.clone(),
    };
    assert!(
        frame(wire.clone())
            .into_result(CommandStatus::Accepted)
            .is_ok()
    );
    let mut generation_key = 0;
    let _ = read_varint(&wire, &mut generation_key).map_err(|err| format!("{err:?}"))?;
    let _ = read_varint(&wire, &mut generation_key).map_err(|err| format!("{err:?}"))?;
    assert_eq!(&wire[generation_key..generation_key + 2], &[0x10, 1]);
    let mut malformed = wire;
    malformed[generation_key + 1] = 0;
    assert!(
        frame(malformed)
            .into_result(CommandStatus::Accepted)
            .is_err()
    );
    Ok(())
}
