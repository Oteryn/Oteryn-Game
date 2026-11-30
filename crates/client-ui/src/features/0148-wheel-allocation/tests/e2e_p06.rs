//! P06 replay: server WHEEL_ALLOCATION replies (current-state query, then a stale-revision Save)
//! with their current Wheel/Atelier frames, applied through the production `request` and
//! `apply_result`; the visible text comes from `panel_text`.
use super::*;

type Error = Box<dyn std::error::Error>;
const CORE_SLOT: usize = 20;

struct Frames {
    receipt: Vec<u8>,
    wheel: Vec<u8>,
    atelier: Vec<u8>,
    resources: Option<Vec<u8>>,
}

struct Captured {
    query: Frames,
    first: Frames,
    first_request: Vec<u8>,
    fifty: Frames,
    fifty_request: Vec<u8>,
    committed: Frames,
    committed_request: Vec<u8>,
    stale: Frames,
    relog: Frames,
    expected: String,
    stale_request: Vec<u8>,
}

fn occurrence(byte: u8) -> [u8; 16] {
    let mut id = [byte; 16];
    id[6] = 0x70;
    id[8] = 0x80;
    id
}

fn wire<T>(result: Result<T, impl std::fmt::Debug>) -> Result<T, Error> {
    result.map_err(|error| format!("{error:?}").into())
}

fn atelier_frame(revision: u64) -> Result<Vec<u8>, Error> {
    wire(atelier::encode_reply(&atelier::AtelierReply {
        refused: false,
        revision,
        gems: Vec::new(),
        grades: Vec::new(),
        quality_quotes: Vec::new(),
        grade_quotes: Vec::new(),
    }))
}

fn wheel_frame(refused: bool, revision: u64, core: u16) -> Result<Vec<u8>, Error> {
    let mut points = [0; 36];
    points[CORE_SLOT] = core;
    wire(wheel::encode_wheel_reply(&wheel::WheelAllocationReply {
        refused,
        revision,
        points,
        vessels: None,
    }))
}

fn fixture() -> Result<Captured, Error> {
    let frames = |refused, revision, core| -> Result<Frames, Error> {
        Ok(Frames {
            receipt: wheel_frame(refused, revision, core)?,
            wheel: wheel_frame(false, revision, core)?,
            atelier: atelier_frame(1)?,
            resources: Some(atelier::resources::encode_reply(&Default::default())),
        })
    };
    let save = |byte, revision, count| {
        let mut points = [0; 36];
        points[CORE_SLOT] = count;
        wire(wheel::encode_wheel_request(
            &wheel::WheelAllocationRequest {
                action: 1,
                occurrence: occurrence(byte),
                expected_revision: revision,
                points,
                vessels: Some([None; 4]),
            },
        ))
    };
    Ok(Captured {
        query: frames(false, 0, 0)?,
        first: frames(false, 1, 25)?,
        first_request: save(2, 0, 25)?,
        fifty: frames(false, 2, 50)?,
        fifty_request: save(3, 1, 50)?,
        committed: frames(false, 3, 25)?,
        committed_request: save(4, 2, 25)?,
        stale: frames(true, 3, 25)?,
        relog: frames(false, 3, 25)?,
        stale_request: save(5, 1, 50)?,
        expected: "atelier_v2=false\nrevision=0\nallocated=0\ncore_slot=0\nstale_refused=true\nstale_current_revision=3\n".into(),
    })
}

fn verify_sequence(path: &std::path::Path) -> Result<(), Error> {
    let mut previous = None;
    for name in ["query", "first", "fifty", "committed", "stale", "relog"] {
        let text = std::fs::read_to_string(path.join(format!("p06-{name}-sequence.txt")))?;
        let session = text
            .split_whitespace()
            .next()
            .ok_or("capture session missing")?;
        let field = |key: &str| -> Result<u64, Error> {
            let raw = text
                .split_whitespace()
                .find_map(|field| field.strip_prefix(key))
                .ok_or_else(|| format!("{name} capture omitted {key}"))?;
            Ok(raw.parse()?)
        };
        let command = field("command=")?;
        let next = field("next_command=")?;
        let before = field("before_sequence=")?;
        let through = field("through_sequence=")?;
        if !session.starts_with("session=") || command == 0 || command >= next || before >= through
        {
            return Err(format!("{name} capture has invalid session or sequence bounds").into());
        }
        if let Some((last_session, last_command, last_sequence)) = previous {
            if name == "relog" {
                if session == last_session {
                    return Err("relog capture reused the original session".into());
                }
            } else if session != last_session || command != last_command || before < last_sequence {
                return Err(format!("{name} capture broke the session or command chain").into());
            }
        }
        previous = Some((session.to_owned(), next, through));
    }
    Ok(())
}

fn captured() -> Result<Captured, Error> {
    let path = std::env::var_os("E2E_ALL_CAPTURE_DIR")
        .ok_or("P06 replay requires this invocation's live capture directory")?;
    let path = std::path::Path::new(&path);
    verify_sequence(path)?;
    let frames = |name: &str| -> Result<Frames, Error> {
        Ok(Frames {
            receipt: std::fs::read(path.join(format!("p06-{name}-receipt.bin")))?,
            wheel: std::fs::read(path.join(format!("p06-{name}-wheel.bin")))?,
            atelier: std::fs::read(path.join(format!("p06-{name}-atelier.bin")))?,
            resources: Some(std::fs::read(
                path.join(format!("p06-{name}-resources.bin")),
            )?),
        })
    };
    Ok(Captured {
        stale_request: std::fs::read(path.join("p06-stale-request.bin"))?,
        query: frames("query")?,
        first: frames("first")?,
        first_request: std::fs::read(path.join("p06-first-request.bin"))?,
        fifty: frames("fifty")?,
        fifty_request: std::fs::read(path.join("p06-fifty-request.bin"))?,
        committed_request: std::fs::read(path.join("p06-committed-request.bin"))?,
        committed: frames("committed")?,
        stale: frames("stale")?,
        relog: frames("relog")?,
        expected: std::fs::read_to_string(path.join("p06-expected.txt"))?,
    })
}

fn value<'a>(expected: &'a str, key: &str) -> Result<&'a str, Error> {
    expected
        .lines()
        .find_map(|line| line.strip_prefix(&format!("{key}=")))
        .ok_or_else(|| format!("expected capture line {key} absent").into())
}

fn response(kind: u32, frames: &Frames) -> WheelResponse {
    WheelResponse {
        kind,
        status: CommandStatus::Accepted,
        payload: frames.receipt.clone(),
        wheel: Some(frames.wheel.clone()),
        atelier: Some(frames.atelier.clone()),
        gift_activation: None,
        resources: frames.resources.clone(),
    }
}

#[test]
#[ignore = "node boot invokes this exact test with its sealed live capture"]
fn e2e_p06_replays_query_and_stale_revision_save() -> Result<(), Error> {
    replay(captured()?)
}

#[test]
fn p06_replay_assertions_accept_the_unit_fixture() -> Result<(), Error> {
    replay(fixture()?)
}

fn replay(captured: Captured) -> Result<(), Error> {
    let e = captured.expected.as_str();
    let revision: u64 = value(e, "revision")?.parse()?;
    assert!(matches!(revision, 0 | 4));
    assert_eq!(value(e, "allocated")?, "0");
    assert_eq!(value(e, "core_slot")?, "0");
    let allocated = 0;
    let initial = wire(wheel::decode_wheel_reply(&captured.query.receipt))?;
    assert!(!initial.refused && initial.revision == revision && initial.points == [0; 36]);
    assert_eq!(
        initial,
        wire(wheel::decode_wheel_reply(&captured.query.wheel))?
    );
    let resources = wire(atelier::resources::decode_reply(
        captured
            .query
            .resources
            .as_deref()
            .ok_or("query resource capture missing")?,
    ))?;
    for frames in [
        &captured.query,
        &captured.first,
        &captured.fifty,
        &captured.committed,
        &captured.stale,
        &captured.relog,
    ] {
        assert_eq!(
            wire(atelier::resources::decode_reply(
                frames
                    .resources
                    .as_deref()
                    .ok_or("resource capture missing")?,
            ))?,
            resources
        );
    }
    let committed = wire(wheel::decode_wheel_reply(&captured.committed.receipt))?;
    let mut committed_points = [0; 36];
    committed_points[CORE_SLOT] = 25;
    assert!(
        !committed.refused
            && committed.revision == revision + 3
            && committed.points == committed_points
    );
    let current = wire(wheel::decode_wheel_reply(&captured.committed.wheel))?;
    assert!(
        !current.refused && current.revision == revision + 3 && current.points == committed_points
    );
    assert_eq!(captured.stale.wheel, captured.committed.wheel);
    assert_eq!(captured.stale.atelier, captured.committed.atelier);
    assert_eq!(captured.stale.resources, captured.committed.resources);
    assert_eq!(captured.relog.wheel, captured.committed.wheel);
    assert_eq!(captured.relog.receipt, captured.committed.wheel);
    let mut panel = WheelPanel {
        selected: true,
        atelier_v2: value(e, "atelier_v2")?.parse()?,
        ..WheelPanel::default()
    };
    let refresh = request(&mut panel, Intent::Refresh, occurrence(1)).ok_or("refresh")?;
    assert_eq!(
        (refresh.kind, refresh.payload.as_slice()),
        (161, &[8, 0][..])
    );
    let query = response(refresh.kind, &captured.query);
    let before_query = panel.clone();
    assert!(
        apply_result(&mut panel, &query),
        "P06_QUERY_REPLAY expected_revision={revision} receipt={:?} wheel={:?} atelier_v2={:?} resources={:02x?} panel_before={before_query:?} panel_after={panel:?}",
        wheel::decode_wheel_reply(&captured.query.receipt),
        wheel::decode_wheel_reply(&captured.query.wheel),
        atelier::v2::decode_reply(&captured.query.atelier),
        captured.query.resources,
    );
    assert!(panel.ready());
    assert_resources(&panel, &resources);
    assert_eq!(
        panel.confirmed_wheel.as_ref().map(|w| w.revision),
        Some(revision)
    );
    assert_eq!(panel.points[CORE_SLOT].to_string(), value(e, "core_slot")?);
    let line = format!("Allocated points: {allocated}. Edited points: {allocated}.");
    assert!(
        panel_text(&panel)
            .split("\r\n")
            .filter(|l| *l == line)
            .count()
            == 1
    );

    let mut stale_panel = None;
    for (count, expected_revision, frames, payload) in [
        (25, revision, &captured.first, &captured.first_request),
        (50, revision + 1, &captured.fifty, &captured.fifty_request),
        (
            25,
            revision + 2,
            &captured.committed,
            &captured.committed_request,
        ),
    ] {
        assert!(panel.set_points(CORE_SLOT, count));
        let save = request(&mut panel, Intent::Save, occurrence(2)).ok_or("save")?;
        let sent = wire(wheel::decode_wheel_request(&save.payload))?;
        let saved = wire(wheel::decode_wheel_request(payload))?;
        assert_eq!(
            saved,
            wheel::WheelAllocationRequest {
                occurrence: saved.occurrence,
                ..sent
            }
        );
        assert_eq!(saved.expected_revision, expected_revision);
        let mut points = [0; 36];
        points[CORE_SLOT] = count;
        assert_eq!(saved.points, points);
        let receipt = wire(wheel::decode_wheel_reply(&frames.receipt))?;
        assert_eq!(receipt, wire(wheel::decode_wheel_reply(&frames.wheel))?);
        assert!(
            !receipt.refused
                && receipt.revision == expected_revision + 1
                && receipt.points == points
        );
        assert!(apply_result(&mut panel, &response(save.kind, frames)));
        assert_eq!(panel.feedback, Some("The server confirmed the request"));
        assert_display(&panel, &receipt, count);
        assert_resources(&panel, &resources);
        if expected_revision == revision {
            stale_panel = Some(panel.clone());
        }
    }

    let mut stale_panel = stale_panel.ok_or("pre-stale panel absent")?;
    assert!(stale_panel.set_points(CORE_SLOT, 50));
    assert!(
        panel_text(&stale_panel)
            .split("\r\n")
            .filter(|line| *line == "Allocated points: 25. Edited points: 50 (not saved).")
            .count()
            == 1
    );
    let save = request(&mut stale_panel, Intent::Save, occurrence(4)).ok_or("stale save")?;
    let sent = wire(wheel::decode_wheel_request(&save.payload))?;
    let attempted = wire(wheel::decode_wheel_request(&captured.stale_request))?;
    let proven = wire(wheel::decode_wheel_request(&captured.fifty_request))?;
    assert_eq!(
        attempted,
        wheel::WheelAllocationRequest {
            occurrence: attempted.occurrence,
            ..sent
        }
    );
    assert_eq!(
        attempted,
        wheel::WheelAllocationRequest {
            occurrence: attempted.occurrence,
            ..proven
        }
    );
    assert!(attempted.expected_revision < committed.revision);
    let refused = wire(wheel::decode_wheel_reply(&captured.stale.receipt))?;
    assert!(
        refused.refused
            && refused.revision == committed.revision
            && refused.points == committed_points
    );
    assert!(apply_result(
        &mut stale_panel,
        &response(save.kind, &captured.stale)
    ));
    assert_eq!(
        stale_panel.feedback,
        Some("The server refused the change; check Premium, points, location and resources")
    );
    assert_eq!(value(e, "stale_refused")?, "true");
    assert_eq!(
        committed.revision.to_string(),
        value(e, "stale_current_revision")?
    );
    assert_display(&stale_panel, &committed, 25);
    assert_resources(&stale_panel, &resources);

    let mut panel = WheelPanel {
        selected: true,
        atelier_v2: panel.atelier_v2,
        ..WheelPanel::default()
    };
    let refresh = request(&mut panel, Intent::Refresh, occurrence(5)).ok_or("relog refresh")?;
    assert!(apply_result(
        &mut panel,
        &response(refresh.kind, &captured.relog)
    ));
    assert_display(&panel, &committed, 25);
    assert_resources(&panel, &resources);

    // A refresh whose current Wheel frame is garbage leaves the confirmed state and blocks edits.
    let confirmed = panel.confirmed_wheel.clone();
    request(&mut panel, Intent::Refresh, occurrence(3)).ok_or("refresh")?;
    let mut broken = response(161, &captured.query);
    broken.wheel = Some(vec![0xff, 0xff]);
    assert!(!apply_result(&mut panel, &broken));
    assert_eq!(
        panel.feedback,
        Some("The current view is unavailable; refresh before editing")
    );
    assert_eq!(panel.confirmed_wheel, confirmed);
    assert!(!panel.synchronized);
    Ok(())
}

fn assert_resources(panel: &WheelPanel, expected: &atelier::resources::ResourceBalances) {
    assert_eq!(panel.confirmed_resources.as_ref(), Some(expected));
    let text = panel_text(panel);
    for line in [
        format!(
            "Gold: {} carried; {} in bank.",
            expected.carried_gold, expected.bank_gold
        ),
        format!(
            "Unrevealed gems carried: {} lesser; {} regular; {} greater.",
            expected.lesser_gems, expected.regular_gems, expected.greater_gems
        ),
        format!(
            "Fragments carried and in Supply Stash: {} basic; {} supreme.",
            expected.basic_fragments, expected.supreme_fragments
        ),
    ] {
        assert_eq!(
            text.split("\r\n")
                .filter(|rendered| *rendered == line)
                .count(),
            1
        );
    }
}

fn assert_display(panel: &WheelPanel, confirmed: &wheel::WheelAllocationReply, count: u16) {
    assert!(panel.ready() && !panel.dirty());
    assert_eq!(panel.confirmed_wheel.as_ref(), Some(confirmed));
    assert_eq!(panel.points, confirmed.points);
    let expected = format!("Allocated points: {count}. Edited points: {count}.");
    assert!(
        panel_text(panel)
            .split("\r\n")
            .filter(|line| *line == expected)
            .count()
            == 1
    );
}

#[test]
fn e2e_p06_rejects_false_positive_captures() -> Result<(), Error> {
    let mut future = fixture()?;
    let mut request = wire(wheel::decode_wheel_request(&future.stale_request))?;
    request.expected_revision = 99;
    future.stale_request = wire(wheel::encode_wheel_request(&request))?;
    let mut refused_every_save = fixture()?;
    refused_every_save.committed.receipt = wheel_frame(true, 1, 25)?;
    let mut preallocated = fixture()?;
    preallocated.query.receipt = wheel_frame(false, 0, 25)?;
    preallocated.query.wheel = preallocated.query.receipt.clone();
    let mut hidden_write = fixture()?;
    hidden_write.relog.receipt = wheel_frame(false, 2, 50)?;
    hidden_write.relog.wheel = hidden_write.relog.receipt.clone();
    let mut changed_atelier = fixture()?;
    changed_atelier.stale.atelier = atelier_frame(2)?;
    let mut refuses_fifty = fixture()?;
    refuses_fifty.fifty.receipt = wheel_frame(true, 1, 25)?;
    let mut absent_resources = fixture()?;
    absent_resources.committed.resources = None;
    absent_resources.stale.resources = None;
    let mut malformed_resources = fixture()?;
    malformed_resources.committed.resources = Some(vec![0xff]);
    malformed_resources.stale.resources = Some(vec![0xff]);
    for (name, capture) in [
        ("refuse 50 points", refuses_fifty),
        ("missing resource projections", absent_resources),
        ("malformed resource projections", malformed_resources),
        ("future revision", future),
        ("refuse every save", refused_every_save),
        ("preallocated baseline", preallocated),
        ("hidden durable write", hidden_write),
        ("changed Atelier", changed_atelier),
    ] {
        let accepted = std::panic::catch_unwind(|| replay(capture)).is_ok_and(|r| r.is_ok());
        assert!(!accepted, "{name} passed");
    }
    Ok(())
}
