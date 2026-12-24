//! Replays the boss difficulty replies the W21 client row captures through the production panel.
use super::*;
use oteryn_client_runtime::{CommandStatus, raw_feature::GatedCommandResult};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

fn unhex(hex: &str) -> TestResult<Vec<u8>> {
    if hex == "-" {
        return Ok(Vec::new());
    }
    (0..hex.len())
        .step_by(2)
        .map(|at| {
            let pair = hex.get(at..at + 2).ok_or("odd hex")?;
            Ok(u8::from_str_radix(pair, 16)?)
        })
        .collect()
}

fn status(name: &str) -> TestResult<CommandStatus> {
    Ok(match name {
        "Accepted" => CommandStatus::Accepted,
        "Rejected" => CommandStatus::Rejected,
        "DuplicateReplay" => CommandStatus::DuplicateReplay,
        "DuplicateOutcomeExpired" => CommandStatus::DuplicateOutcomeExpired,
        other => return Err(format!("status {other}").into()),
    })
}

fn replay(capture: &str) -> TestResult {
    let mut lines = capture.lines();
    let pity_selected = lines.next().ok_or("empty capture")? == "panel 1";
    let mut panel = BossDifficultyPanel {
        selected: true,
        pity_selected,
        open: true,
        ..Default::default()
    };
    let mut replies = 0;
    for line in lines {
        let [op, code, payload, shown] = line.split(' ').collect::<Vec<_>>()[..] else {
            return Err(format!("capture line: {line}").into());
        };
        // What `request` resets before the command leaves.
        panel.feedback = None;
        panel.browsing = false;
        if op == "open" {
            panel.context = None;
            panel.reply = None;
        }
        apply_result(
            &mut panel,
            &GatedCommandResult {
                command_id: 1,
                status: status(code)?,
                server_sequence: 1,
                payload: unhex(payload)?,
            },
        );
        assert_eq!(panel_text(&panel).into_bytes(), unhex(shown)?, "{op}");
        replies += 1;
    }
    assert!(replies > 0, "the capture holds no reply");
    Ok(())
}

#[test]
fn e2e_w21_replays_the_panel_exchanges() -> TestResult {
    match std::env::var_os("E2E_ALL_CAPTURE_DIR") {
        Some(directory) => replay(&std::fs::read_to_string(
            std::path::Path::new(&directory).join("w21-exchanges.txt"),
        )?),
        None => replay(
            "panel 0\nopen Rejected - 456e746572206120626f737320696420616e64206f70656e20697473207365727665722077696e646f770a5468652073657276657220726566757365642074686520646966666963756c747920616374696f6e\n",
        ),
    }
}
