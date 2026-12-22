//! Replays the world-event replies the W05d client row captures through the production panel.
use super::*;
use oteryn_client_runtime::raw_feature::{CommandStatus, GatedCommandResult};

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
    let mut panel = WorldEventPanel {
        selected: true,
        open: true,
        ..Default::default()
    };
    let mut replies = 0;
    for line in capture.lines() {
        let [op, code, payload, shown] = line.split(' ').collect::<Vec<_>>()[..] else {
            return Err(format!("capture line: {line}").into());
        };
        request(&mut panel).ok_or("panel built no command")?;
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
fn e2e_w05d_replays_the_panel_exchanges() -> TestResult {
    match std::env::var_os("E2E_ALL_CAPTURE_DIR") {
        Some(directory) => replay(&std::fs::read_to_string(
            std::path::Path::new(&directory).join("w05d-exchanges.txt"),
        )?),
        None => replay(
            "query Accepted 0803 576f726c64206576656e740d0a4e6f2061637469766520776f726c64206576656e740d0a52657365742065706f63683a2033\nrefused Rejected - 5468652073657276657220726566757365642074686520776f726c642d6576656e74207175657279\n",
        ),
    }
}
