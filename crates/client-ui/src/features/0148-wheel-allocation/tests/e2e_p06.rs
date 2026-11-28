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
    committed: Frames,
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
            resources: None,
        })
    };
    let mut points = [0; 36];
    points[CORE_SLOT] = 50;
    Ok(Captured {
        query: frames(false, 0, 0)?,
        committed: frames(false, 1, 25)?,
        stale: frames(true, 1, 25)?,
        relog: frames(false, 1, 25)?,
        stale_request: wire(wheel::encode_wheel_request(&wheel::WheelAllocationRequest {
            action: 1, occurrence: occurrence(2), expected_revision: 0, points,
            vessels: Some([None; 4]),
        }))?,
        expected: "atelier_v2=false\nrevision=0\nallocated=0\ncore_slot=0\nstale_refused=true\nstale_current_revision=1\n".into(),
    })
}

fn captured() -> Result<Captured, Error> {
    let Some(path) = std::env::var_os("E2E_ALL_CAPTURE_DIR") else {
        return fixture();
    };
    let path = std::path::Path::new(&path);
    let frames = |name: &str| -> Result<Frames, Error> {
        Ok(Frames {
            receipt: std::fs::read(path.join(format!("p06-{name}-receipt.bin")))?,
            wheel: std::fs::read(path.join(format!("p06-{name}-wheel.bin")))?,
            atelier: std::fs::read(path.join(format!("p06-{name}-atelier.bin")))?,
            resources: std::fs::read(path.join(format!("p06-{name}-resources.bin"))).ok(),
        })
    };
    Ok(Captured {
        stale_request: std::fs::read(path.join("p06-stale-request.bin"))?,
        query: frames("query")?,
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
        resources: frames.resources.clone(),
    }
}

#[test]
fn e2e_p06_replays_query_and_stale_revision_save() -> Result<(), Error> {
    replay(captured()?)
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
    let committed = wire(wheel::decode_wheel_reply(&captured.committed.receipt))?;
    let mut committed_points = [0; 36];
    committed_points[CORE_SLOT] = 25;
    assert!(
        !committed.refused
            && committed.revision == revision + 1
            && committed.points == committed_points
    );
    let current = wire(wheel::decode_wheel_reply(&captured.committed.wheel))?;
    assert!(
        !current.refused && current.revision == revision + 1 && current.points == committed_points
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
    assert_eq!(
        panel.confirmed_wheel.as_ref().map(|w| w.revision),
        Some(revision)
    );
    assert_eq!(panel.points[CORE_SLOT].to_string(), value(e, "core_slot")?);
    let line = format!("Allocated points: {allocated}. Edited points: {allocated}.");
    assert!(panel_text(&panel).split("\r\n").any(|l| l == line));

    // Editing then saving sends the confirmed revision; the server answers a stale refusal.
    assert!(panel.set_points(CORE_SLOT, 50));
    let edited = format!(
        "Allocated points: {allocated}. Edited points: {} (not saved).",
        allocated
            - u32::from(
                panel
                    .confirmed_wheel
                    .as_ref()
                    .map_or(0, |w| w.points[CORE_SLOT])
            )
            + 50
    );
    assert!(panel_text(&panel).split("\r\n").any(|l| l == edited));
    let save = request(&mut panel, Intent::Save, occurrence(2)).ok_or("save")?;
    let sent = wire(wheel::decode_wheel_request(&save.payload))?;
    assert_eq!(
        (sent.action, sent.expected_revision, sent.points[CORE_SLOT]),
        (1, revision, 50)
    );
    let attempted = wire(wheel::decode_wheel_request(&captured.stale_request))?;
    assert!(attempted.expected_revision < committed.revision);
    assert_eq!(
        attempted,
        wheel::WheelAllocationRequest {
            occurrence: attempted.occurrence,
            ..sent
        }
    );
    let refused = wire(wheel::decode_wheel_reply(&captured.stale.receipt))?;
    assert!(
        refused.refused
            && refused.revision == committed.revision
            && refused.points == committed_points
    );
    assert!(apply_result(&mut panel, &response(161, &captured.stale)));
    assert_eq!(
        panel.feedback,
        Some("The server refused the change; check Premium, points, location and resources")
    );
    assert_eq!(value(e, "stale_refused")?, "true");
    assert_eq!(
        panel
            .confirmed_wheel
            .as_ref()
            .map(|w| w.revision.to_string())
            .as_deref(),
        Some(value(e, "stale_current_revision")?)
    );
    assert!(!panel.dirty());
    assert_eq!(panel.points, committed_points);
    assert!(
        panel_text(&panel)
            .split("\r\n")
            .any(|l| l == "Allocated points: 25. Edited points: 25.")
    );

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
    for (name, capture) in [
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
