//! S17a replay: the cast control replies recorded from a node, fed back into the production
//! panel. A node without the cast service answers only the state query; when a cast could start,
//! the capture also holds the Start and Stop replies.
use super::*;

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
        selected: true,
        ..Panel::default()
    };
    let mut actions = Vec::new();
    for line in text.lines() {
        let ["control", action, payload, shown] = line.split(' ').collect::<Vec<_>>()[..] else {
            return Err(format!("malformed capture line: {line}").into());
        };
        let action: usize = action.parse()?;
        // The panel itself must offer the recorded action in this state.
        command(&panel, action)?;
        let message =
            Message::decode(&unhex(payload)?).map_err(|error| format!("decode: {error:?}"))?;
        panel.apply(message)?;
        assert_eq!(hex(panel_text(&panel).as_bytes()), shown, "{action}");
        assert_eq!(panel.active, action == 0, "{action}");
        actions.push(action);
    }
    assert!(
        actions == [5] || actions == [5, 0, 1],
        "recorded actions: {actions:?}"
    );
    assert!(panel_text(&panel).starts_with("Casting off"));
    assert!(command(&panel, 1).is_err(), "Stop offered without a cast");
    Ok(())
}

fn fixture() -> Result<String, Error> {
    let mut panel = Panel {
        selected: true,
        ..Panel::default()
    };
    let mut text = String::new();
    for (action, message) in [
        (5, Message::End),
        (
            0,
            Message::CasterState {
                cast_id: [7; 16],
                revision: 1,
                epoch: 1,
                delay: 0,
                count: 0,
            },
        ),
        (1, Message::End),
    ] {
        let payload = message
            .encode()
            .map_err(|error| format!("encode: {error:?}"))?;
        panel.apply(message)?;
        text.push_str(&format!(
            "control {action} {} {}\n",
            hex(&payload),
            hex(panel_text(&panel).as_bytes())
        ));
    }
    Ok(text)
}

#[test]
fn e2e_s17a_client_replays_cast_control_replies() -> Result<(), Error> {
    match std::env::var_os("E2E_ALL_CAPTURE_DIR") {
        Some(path) => replay(&std::fs::read_to_string(
            std::path::Path::new(&path).join("s17a-exchanges.txt"),
        )?),
        None => replay(&fixture()?),
    }
}
