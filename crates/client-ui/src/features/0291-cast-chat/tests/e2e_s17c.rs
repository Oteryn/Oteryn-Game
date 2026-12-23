//! S17c replay: the caster state and the answer to a chat line sent without a cast, recorded from
//! a node. The state goes back into the production panels, which must offer no chat or moderation.
//! Viewer chat has no capture: no node-boot route issues a viewer ticket.
use super::*;
use crate::cast_control;
use oteryn_client_runtime::cast::Message;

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
    let mut control = cast_control::Panel {
        selected: true,
        ..Default::default()
    };
    let lines: Vec<Vec<&str>> = text.lines().map(|line| line.split(' ').collect()).collect();
    let [state, answer] = &lines[..] else {
        return Err("expected the control and the chat line".into());
    };
    let ["control", "5", payload, shown] = state[..] else {
        return Err(format!("malformed control line: {state:?}").into());
    };
    let ["chat", status, _] = answer[..] else {
        return Err(format!("malformed chat line: {answer:?}").into());
    };
    control.apply(Message::decode(&unhex(payload)?).map_err(|error| format!("{error:?}"))?)?;
    assert_eq!(hex(cast_control::panel_text(&control).as_bytes()), shown);
    assert!(!control.active);
    assert_ne!(status, "Accepted", "chat accepted without a cast");
    let panel = Panel {
        selected: true,
        ..Default::default()
    };
    let subject = "03".repeat(16);
    for action in 0..=4 {
        assert_eq!(
            protocol::command(&panel, &control, "hello", &subject, action, [1; 16]).err(),
            Some("No active cast chat"),
            "{action}"
        );
    }
    Ok(())
}

fn fixture() -> Result<String, Error> {
    let mut control = cast_control::Panel::default();
    let payload = Message::End
        .encode()
        .map_err(|error| format!("encode: {error:?}"))?;
    control.apply(Message::End)?;
    Ok(format!(
        "control 5 {} {}\nchat Rejected \n",
        hex(&payload),
        hex(cast_control::panel_text(&control).as_bytes())
    ))
}

#[test]
fn e2e_s17c_client_replays_chat_refused_without_a_cast() -> Result<(), Error> {
    match std::env::var_os("E2E_ALL_CAPTURE_DIR") {
        Some(path) => replay(&std::fs::read_to_string(
            std::path::Path::new(&path).join("s17c-exchanges.txt"),
        )?),
        None => replay(&fixture()?),
    }
}
