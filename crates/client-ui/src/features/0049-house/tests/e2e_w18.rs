//! Replays the house catalogue and the refused bid of the W18 client row through the panel.
use super::*;
use oteryn_client_runtime::house::Action;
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

fn utf8(hex: &str) -> TestResult<String> {
    Ok(String::from_utf8(unhex(hex)?)?)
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
    let mut panel = Panel::default();
    let mut bid = None;
    let mut replies = 0;
    for line in capture.lines() {
        match line.split(' ').collect::<Vec<_>>()[..] {
            ["world", world] => {
                let world = unhex(world)?.try_into().map_err(|_| "world")?;
                panel.admitted(world, &[49]);
                panel.town = "oteryn:content.area.city.thais".into();
            }
            ["bid", index, amount] => bid = Some((index.parse()?, amount.parse()?)),
            [op @ ("query" | "reply"), code, payload, shown] => {
                let command = if op == "query" {
                    request(&mut panel, None, false)?
                } else {
                    let (index, amount) = bid.take().ok_or("reply without a bid")?;
                    panel.index = index;
                    request(&mut panel, Some(&Action::Bid(amount)), false)?
                };
                panel.apply(
                    &command,
                    &GatedCommandResult {
                        command_id: 1,
                        status: status(code)?,
                        server_sequence: 1,
                        payload: unhex(payload)?,
                    },
                );
                assert_eq!(panel_text(&panel), utf8(shown)?, "{op}");
                replies += 1;
            }
            _ => return Err(format!("capture line: {line}").into()),
        }
    }
    assert!(replies > 0, "the capture holds no reply");
    Ok(())
}

fn fixture() -> String {
    format!(
        "world {}\nquery Rejected - 486f757365730d0a5468652073657276657220726566757365642074686520726571756573740d0a4e6f20686f75736573206f6e207468697320706167652e2043686f6f7365206120746f776e20616e6420517565727920746f20726566726573682e0d0a456e64206f6620636174616c6f677565\n",
        "01934f107c027001805b3b1122334401"
    )
}

#[test]
fn e2e_w18_replays_the_client_row() -> TestResult {
    match std::env::var_os("E2E_ALL_CAPTURE_DIR") {
        Some(directory) => replay(&std::fs::read_to_string(
            std::path::Path::new(&directory).join("w18-exchanges.txt"),
        )?),
        None => replay(&fixture()),
    }
}
