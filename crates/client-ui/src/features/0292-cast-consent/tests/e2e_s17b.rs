//! S17b replay: the consent query, change and restore recorded from a node, fed back into the
//! production consent panel. The viewer side has no capture: no node-boot route issues a ticket.
use super::*;
use crate::cast_control::{Message, Panel};

type Error = Box<dyn std::error::Error>;

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn unhex(text: &str) -> Result<Vec<u8>, Error> {
    if !text.len().is_multiple_of(2) || !text.is_ascii() {
        return Err("malformed capture hex".into());
    }
    (0..text.len())
        .step_by(2)
        .map(|at| Ok(u8::from_str_radix(&text[at..at + 2], 16)?))
        .collect()
}

fn replay(text: &str) -> Result<(), Error> {
    let mut panel = Panel {
        consent_selected: true,
        ..Panel::default()
    };
    let mut steps = Vec::new();
    for line in text.lines() {
        let ["consent", request, payload, shown] = line.split(' ').collect::<Vec<_>>()[..] else {
            return Err(format!("malformed capture line: {line}").into());
        };
        let allowed = match request {
            "query" => None,
            "on" => Some(true),
            "off" => Some(false),
            other => return Err(format!("unexpected request {other}").into()),
        };
        // The panel itself must offer the recorded request in this state.
        protocol::request(&panel, allowed)?;
        let revision = panel.consent_revision;
        protocol::apply(&mut panel, &unhex(payload)?)?;
        assert_eq!(hex(panel_text(&panel).as_bytes()), shown, "{request}");
        if let Some(allowed) = allowed {
            assert_eq!(panel.allow_shown, allowed);
            assert!(panel.consent_revision > revision, "revision not advanced");
        }
        steps.push((allowed, panel.allow_shown));
    }
    let initial = steps.first().ok_or("empty capture")?.1;
    assert_eq!(
        steps,
        [
            (None, initial),
            (Some(!initial), !initial),
            (None, !initial),
            (Some(initial), initial),
            (None, initial),
        ]
    );
    Ok(())
}

fn fixture() -> Result<String, Error> {
    let mut panel = Panel {
        consent_selected: true,
        ..Panel::default()
    };
    let mut text = String::new();
    for (request, revision, allowed) in [
        ("query", 0, false),
        ("on", 1, true),
        ("query", 1, true),
        ("off", 2, false),
        ("query", 2, false),
    ] {
        let payload = Message::ConsentState { revision, allowed }
            .encode()
            .map_err(|error| format!("encode: {error:?}"))?;
        protocol::apply(&mut panel, &payload)?;
        text.push_str(&format!(
            "consent {request} {} {}\n",
            hex(&payload),
            hex(panel_text(&panel).as_bytes())
        ));
    }
    Ok(text)
}

#[test]
fn e2e_s17b_client_replays_consent_change_and_restore() -> Result<(), Error> {
    match std::env::var_os("E2E_ALL_CAPTURE_DIR") {
        Some(path) => replay(&std::fs::read_to_string(
            std::path::Path::new(&path).join("s17b-exchanges.txt"),
        )?),
        None => replay(&fixture()?),
    }
}
