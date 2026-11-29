//! Shared M01 capture reader for the live qualification row and native replay regression tests.
use super::{CommandStatus, GatedCommandResult, WalkDisposition, WalkResponse, project};
use std::path::Path;

pub(super) fn capture_prefix(scenario: &str) -> ReplayResult<&'static str> {
    match scenario {
        "M01.client" => Ok("m01"),
        "M01.full" => Ok("m01full"),
        _ => Err("unknown M01 scenario".into()),
    }
}

pub(super) fn selects_m01(batch: &str, scenario: &str) -> bool {
    let index = match scenario {
        "M01.client" => 128,
        "M01.full" => 307,
        _ => return false,
    };
    if batch == "all" {
        return true;
    }
    batch.split_once(':').is_some_and(|(start, len)| {
        start
            .parse::<usize>()
            .ok()
            .zip(len.parse::<usize>().ok())
            .is_some_and(|(start, len)| start <= index && index - start < len)
    })
}

pub(super) const LANDINGS: [&str; 4] = ["land-1", "land-2", "land-3", "land-4"];

pub(super) const RECEIPTS: [&str; 10] = [
    "autowalk",
    "return-walk",
    "interrupt-walk",
    "stop",
    "turn-east",
    "turn-south",
    "turn-west",
    "turn-north",
    "follow",
    "stop-follow",
];

type ReplayResult<T> = Result<T, Box<dyn std::error::Error>>;

pub(super) fn read_result(bytes: &[u8], session: &str) -> ReplayResult<(u64, GatedCommandResult)> {
    let split = bytes
        .iter()
        .position(|&byte| byte == b'\n')
        .ok_or("missing M01 receipt header")?;
    if &bytes[..split] != session.as_bytes() {
        return Err("M01 receipt session mismatch".into());
    }
    Ok(GatedCommandResult::decode_wire_frame(&bytes[split + 1..])?)
}

pub(super) fn replay(
    root: &Path,
    run: &str,
    batch: &str,
    session: &str,
    scenario: &str,
) -> ReplayResult<()> {
    let prefix = capture_prefix(scenario)?;
    if run.is_empty() || run.contains(char::is_whitespace) || !selects_m01(batch, scenario) {
        return Err("M01 replay requires a run identity and a batch selecting the M01 row".into());
    }
    if std::fs::read_to_string(root.join(format!("{prefix}-run")))?
        != format!("{scenario} {batch} {run} {session}\n")
    {
        return Err("M01 capture run, batch, or session mismatch".into());
    }
    if std::fs::read_to_string(root.join(format!("{prefix}-complete")))? != format!("{scenario}\n")
    {
        return Err("M01 live journey did not complete".into());
    }
    let mut previous_sequence = 0;
    let mut generation = None;
    // Commands 1 and 2 are STEP; command 12 reads the active FOLLOW state.
    for (name, expected_id) in RECEIPTS.into_iter().zip([3, 4, 5, 6, 7, 8, 9, 10, 11, 13]) {
        let (frame_generation, result) = read_result(
            &std::fs::read(root.join(format!("{prefix}-{name}")))?,
            session,
        )?;
        if *generation.get_or_insert(frame_generation) != frame_generation {
            return Err(format!("M01 {name} changed connection generation").into());
        }
        if result.command_id != expected_id || result.server_sequence <= previous_sequence {
            return Err(
                format!("M01 {name} did not advance command identity and server sequence").into(),
            );
        }
        let expected = WalkResponse {
            status: CommandStatus::Accepted,
            disposition: Some(WalkDisposition::Accepted),
        };
        if project(&result)? != expected {
            return Err(format!("M01 {name} did not replay as Accepted").into());
        }
        previous_sequence = result.server_sequence;
    }
    Ok(())
}
