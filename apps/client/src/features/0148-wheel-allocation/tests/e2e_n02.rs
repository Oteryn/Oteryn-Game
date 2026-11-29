//! N02 replay: a captured Wheel allocation Save feeds the named-build path of the production
//! client: save a named build, export its code, import it into a fresh panel, and a malformed code.
//! Consumers: `submit` in `presets.rs` over client-ui `PresetBook` / `WheelPanel::import_build`.
use super::submit;
use crate::{
    combat_input::PlayCommand,
    play::{PlayLink, mailbox::lock, play_channel},
};
use oteryn_client_ui::wheel_allocation::{
    CommandStatus, WheelResponse, panel_text, presets::PresetBook, wheel,
};

type Error = Box<dyn std::error::Error>;
const CORE_SLOT: usize = 20;
const PRESET_OK: &str = "Preset updated. Loaded points are proposals; Save Wheel submits them.";

struct Frames {
    session: String,
    atelier_v2: bool,
    kind: u32,
    status: CommandStatus,
    receipt: Vec<u8>,
    wheel: Vec<u8>,
    atelier: Vec<u8>,
    resources: Option<Vec<u8>>,
    request: Vec<u8>,
    diagram: oteryn_session::GatedCommandResult,
}

struct Captured {
    character: oteryn_session::CharacterId,
    save_stream: Vec<u8>,
    preview: Vec<u8>,
    relog_stream: Vec<u8>,
    query: Frames,
    save: Frames,
    relog: Frames,
    initial: [u16; 36],
    saved: [u16; 36],
    saved_revision: u64,
}

fn wire<T>(result: Result<T, impl std::fmt::Debug>) -> Result<T, Error> {
    result.map_err(|error| format!("{error:?}").into())
}

fn captured() -> Result<Captured, Error> {
    let path = std::env::var_os("E2E_ALL_CAPTURE_DIR").ok_or("N02 requires live captures")?;
    let path = std::path::Path::new(&path);
    let read = |name: &str| -> Result<Frames, Error> {
        let metadata = std::fs::read_to_string(path.join(format!("n02-{name}-wire.txt")))?;
        let fields: Vec<_> = metadata.split_whitespace().collect();
        let [session, sequence, kind, status, atelier_v2, diagram_id] = fields.as_slice() else {
            return Err("invalid N02 wire metadata".into());
        };
        {
            let binding = std::env::var("N02_REPLAY_BINDING")?;
            let expected: Vec<_> = binding.split_whitespace().collect();
            let [admission, query, save, relog, relog_sequence] = expected.as_slice() else {
                return Err("invalid N02 replay binding".into());
            };
            let (expected_session, expected_sequence) = match name {
                "query" => (admission, query),
                "save" => (admission, save),
                "relog" => (relog, relog_sequence),
                _ => return Err("unknown N02 capture".into()),
            };
            if *session != *expected_session
                || *sequence != *expected_sequence
                || admission == relog
                || query.parse::<u64>()? >= save.parse::<u64>()?
            {
                return Err(
                    "N02 capture does not match the live session and reply sequence".into(),
                );
            }
        }
        let kind = kind.parse()?;
        let status = match status.parse::<u32>()? {
            value if value == CommandStatus::Accepted as u32 => CommandStatus::Accepted,
            _ => return Err("N02 capture status was not Accepted".into()),
        };
        let atelier_v2 = match *atelier_v2 {
            "1" => true,
            _ => return Err("invalid negotiated Atelier mode".into()),
        };
        Ok(Frames {
            session: session.to_string(),
            atelier_v2,
            kind,
            status,
            receipt: std::fs::read(path.join(format!("n02-{name}-receipt.bin")))?,
            wheel: std::fs::read(path.join(format!("n02-{name}-wheel.bin")))?,
            atelier: std::fs::read(path.join(format!("n02-{name}-atelier.bin")))?,
            resources: Some(std::fs::read(
                path.join(format!("n02-{name}-resources.bin")),
            )?),
            request: std::fs::read(path.join(format!("n02-{name}-request.bin")))?,
            diagram: oteryn_session::GatedCommandResult {
                command_id: diagram_id.parse()?,
                server_sequence: sequence.parse()?,
                status,
                payload: std::fs::read(path.join(format!("n02-{name}-diagram.bin")))?,
            },
        })
    };
    let initial = [0; 36];
    let mut saved = initial;
    saved[CORE_SLOT] = 25;
    let character = std::fs::read(path.join("n02-admission-character.bin"))?;
    Ok(Captured {
        character: wire(oteryn_session::CharacterId::decode(&character))?,
        save_stream: std::fs::read(path.join("n02-save-stream.bin"))?,
        preview: std::fs::read(path.join("n02-preview-diagram.bin"))?,
        relog_stream: std::fs::read(path.join("n02-relog-stream.bin"))?,

        query: read("query")?,
        save: read("save")?,
        relog: read("relog")?,
        initial,
        saved,
        saved_revision: 1,
    })
}

fn response(frames: &Frames) -> WheelResponse {
    WheelResponse {
        kind: frames.kind,
        status: frames.status,
        payload: frames.receipt.clone(),
        wheel: Some(frames.wheel.clone()),
        atelier: Some(frames.atelier.clone()),
        resources: frames.resources.clone(),
    }
}

fn session_text(id: oteryn_protocol_oteryn::GameSessionId) -> String {
    let mut text = String::with_capacity(36);
    use std::fmt::Write;
    for (index, byte) in id.as_bytes().iter().enumerate() {
        if matches!(index, 4 | 6 | 8 | 10) {
            text.push('-');
        }
        let _ = write!(text, "{byte:02x}");
    }
    text
}

async fn apply_diagram<S: oteryn_session::SessionStream>(
    session: &mut oteryn_session::Session<S>,
    link: &PlayLink,
    outbox: &crate::play::Outbox,
    receiver: &mut tokio::sync::mpsc::UnboundedReceiver<PlayCommand>,
    expected: &[u8],
) -> Result<oteryn_session::GatedCommandResult, Error> {
    use crate::play::feature_0148_wheel_allocation::input::wheel_presentation;
    wheel_presentation::query(&mut lock(&link.mailbox), &link.commands);
    let PlayCommand::Feature(command) = receiver.try_recv()? else {
        return Err("Wheel control did not request a preview".into());
    };
    let result = oteryn_client_runtime::raw_feature::send(session, &command).await?;
    assert_eq!(result.status, CommandStatus::Accepted);
    assert_eq!(result.payload, expected);
    outbox.wheel_presentation_result(&command, &result);
    let panel = link.wheel_panel();
    use oteryn_client_ui::wheel_allocation::diagram;
    let live = diagram::current(&panel).ok_or("client rejected the current live diagram")?;
    assert_eq!(live.available, 25);
    assert!(live.eligible && live.draft_valid);
    assert_eq!(
        diagram::graph::rgba(&panel)
            .ok_or("missing Wheel rendering")?
            .len(),
        384 * 384 * 4
    );
    Ok(result)
}

fn preset(link: &PlayLink, action: usize, path: &std::path::Path) {
    super::submit_shared(
        &link.mailbox,
        lock(&link.mailbox),
        action,
        String::new(),
        path.to_path_buf(),
        false,
    );
}

#[tokio::test]
#[ignore = "requires a fresh N02 node capture"]
async fn e2e_n02_named_build_export_import_and_malformed_code() -> Result<(), Error> {
    let captured = captured()?;
    // Session emits a bootstrap to the sink. The admitted grant is opaque to the
    // decoder and never stored in qualification capture files.
    let admission = || oteryn_session::Admission {
        appearance_items: None,
        schema_revision: 1,
        character_id: captured.character,
        admission_material: b"n02-replay",
        client_build_id: "oteryn-dev-client/world-qualification",
        supported_capabilities: oteryn_session::CLIENT_SUPPORTED_CAPABILITIES,
        deadline: std::time::Duration::from_secs(2),
    };
    let mut save_wire = captured.save_stream.as_slice();
    let mut session = oteryn_session::Session::admit(
        tokio::io::join(&mut save_wire, tokio::io::sink()),
        admission(),
    )
    .await?;
    let mut relog_wire = captured.relog_stream.as_slice();
    let mut fresh_session = oteryn_session::Session::admit(
        tokio::io::join(&mut relog_wire, tokio::io::sink()),
        admission(),
    )
    .await?;
    assert_eq!(
        session_text(session.join_snapshot().game_session_id),
        captured.query.session
    );
    assert_eq!(
        session_text(session.join_snapshot().game_session_id),
        captured.save.session
    );
    assert_eq!(
        session_text(fresh_session.join_snapshot().game_session_id),
        captured.relog.session
    );
    let (link, mut receiver, outbox) = play_channel();
    outbox.wheel_initialize(true, captured.query.atelier_v2);
    outbox.wheel_presentation_initialize(true);
    link.open_wheel();
    let PlayCommand::Wheel(query) = receiver.try_recv()? else {
        return Err("Wheel control did not send a refresh".into());
    };
    assert_eq!(query.payload, captured.query.request);
    let result = oteryn_client_runtime::wheel_allocation::send(&mut session, &query).await?;
    assert_eq!(result, response(&captured.query));
    outbox.wheel_result(&result);
    assert_eq!(
        apply_diagram(
            &mut session,
            &link,
            &outbox,
            &mut receiver,
            &captured.query.diagram.payload
        )
        .await?,
        captured.query.diagram,
    );
    let mut mailbox = lock(&link.mailbox);
    assert!(mailbox.wheel.open && mailbox.wheel.ready());
    assert_eq!(mailbox.wheel.points, captured.initial);

    // Route the allocation through the native Wheel presentation handlers.
    use crate::play::feature_0148_wheel_allocation::input::wheel_presentation::{Action, activate};
    let nonce = mailbox
        .wheel
        .diagram
        .reply
        .as_ref()
        .ok_or("missing Wheel diagram")?
        .request
        .nonce;
    activate(
        &mut mailbox,
        &link.commands,
        Action::Slot {
            nonce,
            index: CORE_SLOT,
        },
    );
    activate(&mut mailbox, &link.commands, Action::Points(25));
    assert_eq!(mailbox.wheel.points, captured.saved);
    drop(mailbox);
    activate(&mut lock(&link.mailbox), &link.commands, Action::Apply);
    assert!(matches!(
        receiver.try_recv(),
        Err(tokio::sync::mpsc::error::TryRecvError::Empty)
    ));
    let preview = apply_diagram(
        &mut session,
        &link,
        &outbox,
        &mut receiver,
        &captured.preview,
    )
    .await?;
    assert_eq!(preview.command_id, captured.query.diagram.command_id + 1);
    assert!(captured.query.diagram.server_sequence < preview.server_sequence);
    assert!(preview.server_sequence < captured.save.diagram.server_sequence);
    activate(&mut lock(&link.mailbox), &link.commands, Action::Apply);
    let PlayCommand::Wheel(save) = receiver.try_recv()? else {
        return Err("Wheel control did not send Save".into());
    };
    assert_eq!(save.kind, wheel::COMMAND_TYPE_WHEEL_ALLOCATION);
    assert!(save.mutation);
    let mut decoded = wire(wheel::decode_wheel_request(&save.payload))?;
    let live = wire(wheel::decode_wheel_request(&captured.save.request))?;
    // The UI generates its own occurrence. Compare all semantic fields.
    assert_ne!(decoded.occurrence, [0; 16]);
    decoded.occurrence = live.occurrence;
    assert_eq!(decoded, live);
    assert_eq!(decoded.action, 1);
    assert_eq!(decoded.expected_revision, 0);
    assert_eq!(decoded.points, captured.saved);
    assert!(decoded.vessels.is_none());
    let result = oteryn_client_runtime::wheel_allocation::send(&mut session, &save).await?;
    assert_eq!(result, response(&captured.save));
    outbox.wheel_result(&result);
    let mut mailbox = lock(&link.mailbox);
    assert_eq!(
        mailbox.wheel.feedback,
        Some("The server confirmed the request")
    );
    assert_eq!(mailbox.wheel.points, captured.saved);
    let rendered = panel_text(&mailbox.wheel);
    for expected in [
        "The server confirmed the request",
        "Gold: 50 carried; 0 in bank.",
        "Allocated points: 25. Edited points: 25.",
    ] {
        assert_eq!(rendered.lines().filter(|line| *line == expected).count(), 1);
    }
    assert_eq!(
        mailbox
            .wheel
            .confirmed_wheel
            .as_ref()
            .map(|state| state.revision),
        Some(captured.saved_revision)
    );

    // Save a named build and read it back from disk.
    let fixture = tempfile::tempdir()?;
    let path = fixture.path().join("oteryn-n02.json");
    let code = format!(
        "OW1:{}",
        captured
            .saved
            .iter()
            .map(u16::to_string)
            .collect::<Vec<_>>()
            .join(",")
    );
    let board = mailbox
        .wheel
        .vessel_board
        .as_ref()
        .ok_or("live v2 Vessel board absent")?;
    assert_eq!(
        board
            .slots
            .iter()
            .map(|slot| slot.quality)
            .collect::<Vec<_>>(),
        [0, 1, 2, 0, 2, 1, 2, 2]
    );
    assert!(
        board
            .slots
            .iter()
            .all(|slot| !slot.open && slot.gem.is_none())
    );
    let named = format!("{code}#v2:{}", ["-"; 8].join(","));
    mailbox.wheel.preset_fields[0] = "Core build".into();
    drop(mailbox);
    preset(&link, 0, &path);
    let panel = link.wheel_panel();
    assert_eq!(panel.preset_feedback, PRESET_OK);
    assert_eq!(panel.preset_book.0.len(), 1);
    assert_eq!(panel.preset_book.0.get("Core build"), Some(&named));
    assert_eq!(PresetBook::load(&path)?.0.get("Core build"), Some(&named));

    preset(&link, 3, &path);
    let exported = link.wheel_panel().preset_fields[1].clone();
    assert_eq!(exported, code);
    preset(&link, 4, &path);
    assert_eq!(
        link.wheel_panel().preset_fields[1],
        code.replacen("OW1:", "oteryn://wheel/v1/", 1)
    );

    assert_eq!(
        apply_diagram(
            &mut session,
            &link,
            &outbox,
            &mut receiver,
            &captured.save.diagram.payload
        )
        .await?,
        captured.save.diagram,
    );
    drop(session);
    assert!(save_wire.is_empty(), "unread bytes in the live Save stream");
    preset(&link, 7, &path);
    let panel = link.wheel_panel();
    assert_eq!(panel.preset_feedback, PRESET_OK);
    let tibia = panel.preset_fields[1].clone();
    assert!(tibia.starts_with("K0"));

    // A fresh panel, synchronised to the live relog state, imports the exported code.
    let (fresh_link, mut fresh_receiver, fresh_outbox) = play_channel();
    fresh_outbox.wheel_initialize(true, captured.relog.atelier_v2);
    fresh_outbox.wheel_presentation_initialize(true);
    fresh_link.open_wheel();
    let PlayCommand::Wheel(relog) = fresh_receiver.try_recv()? else {
        return Err("fresh Wheel control did not send a refresh".into());
    };
    assert_eq!(relog.payload, captured.relog.request);
    let result = oteryn_client_runtime::wheel_allocation::send(&mut fresh_session, &relog).await?;
    assert_eq!(result, response(&captured.relog));
    fresh_outbox.wheel_result(&result);
    assert_eq!(fresh_link.wheel_panel().points, captured.saved);
    assert!(!fresh_link.wheel_panel().dirty());
    assert_eq!(
        apply_diagram(
            &mut fresh_session,
            &fresh_link,
            &fresh_outbox,
            &mut fresh_receiver,
            &captured.relog.diagram.payload,
        )
        .await?,
        captured.relog.diagram,
    );
    drop(fresh_session);
    assert!(
        relog_wire.is_empty(),
        "unread bytes in the live relog stream"
    );
    for code in [exported, tibia] {
        {
            let mut fresh = lock(&fresh_link.mailbox);
            let nonce = oteryn_client_ui::wheel_allocation::diagram::metadata(&fresh.wheel)
                .ok_or("missing relog diagram")?
                .request
                .nonce;
            activate(
                &mut fresh,
                &fresh_link.commands,
                Action::Slot {
                    nonce,
                    index: CORE_SLOT,
                },
            );
            activate(&mut fresh, &fresh_link.commands, Action::Points(0));
            assert_eq!(fresh.wheel.points, captured.initial);
            fresh.wheel.preset_fields[1] = code;
        }
        preset(&fresh_link, 5, &path);
        let panel = fresh_link.wheel_panel();
        assert_eq!(panel.preset_feedback, PRESET_OK);
        assert_eq!(panel.points, captured.saved);
        assert!(!panel.dirty());
    }

    let before = fresh_link.wheel_panel();
    let mut over = captured.saved;
    over[CORE_SLOT] = 51;
    let over = format!(
        "OW1:{}",
        over.iter()
            .map(u16::to_string)
            .collect::<Vec<_>>()
            .join(",")
    );
    for (bad, message) in [
        ("OW1:1,2,3".to_string(), "Build needs 36 slots"),
        ("not a build".to_string(), "Use an Oteryn Wheel code or URL"),
        (over, "Slot points exceed capacity"),
    ] {
        lock(&fresh_link.mailbox).wheel.preset_fields[1] = bad.clone();
        preset(&fresh_link, 5, &path);
        let mut expected = before.clone();
        expected.preset_fields[1] = bad;
        expected.preset_feedback = message.into();
        assert_eq!(fresh_link.wheel_panel(), expected);
    }
    std::fs::remove_file(path)?;
    Ok(())
}

#[test]
fn loading_build_clears_pending_reset_for_both_import_paths() -> Result<(), Error> {
    let (link, _receiver, _outbox) = play_channel();
    let mut mailbox = lock(&link.mailbox);
    mailbox.wheel.selected = true;
    mailbox.wheel.synchronized = true;
    mailbox.wheel.confirmed_wheel = Some(wheel::WheelAllocationReply {
        refused: false,
        revision: 0,
        points: [0; 36],
        vessels: None,
    });
    mailbox.wheel.confirmed_atelier =
        Some(oteryn_client_ui::wheel_allocation::atelier::AtelierReply {
            refused: false,
            revision: 0,
            gems: vec![],
            grades: vec![],
            quality_quotes: vec![],
            grade_quotes: vec![],
        });
    assert!(mailbox.wheel.set_points(CORE_SLOT, 25));
    let initial = mailbox.wheel.points;
    let code = mailbox.wheel.build_code();
    mailbox.wheel.preset_fields[0] = "Saved".into();
    mailbox.wheel.preset_fields[1] = code.clone();
    mailbox.wheel.preset_book.0.insert("Saved".into(), code);
    for action in [1, 5] {
        mailbox.wheel.diagram.reset_requested = true;
        mailbox.wheel.points = [0; 36];
        submit(&mut mailbox, action, std::path::Path::new("unused"));
        assert_eq!(mailbox.wheel.preset_feedback, PRESET_OK);
        assert_eq!(mailbox.wheel.points, initial);
        assert!(!mailbox.wheel.diagram.reset_requested);
    }
    mailbox.wheel.diagram.reset_requested = true;
    mailbox.wheel.preset_fields[1] = "invalid".into();
    submit(&mut mailbox, 5, std::path::Path::new("unused"));
    assert!(mailbox.wheel.diagram.reset_requested);
    Ok(())
}
