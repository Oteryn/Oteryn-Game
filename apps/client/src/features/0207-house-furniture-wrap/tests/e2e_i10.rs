//! I10 replay: server house-furniture wrap replies applied by the production client reducer.
//!
//! The consumer is `apply` in `apps/client/src/features/0207-house-furniture-wrap/protocol.rs`
//! (capability 207, command 402). Live captures include the sent request payload, the observed
//! command status as a big-endian u32, and the server reply payload.
use std::path::{Path, PathBuf};

use super::*;
use oteryn_client_runtime::raw_feature::house_wrap::{Action, Refusal, Reply, Request};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

const PROBES: [(&str, Action, u64, Refusal); 3] = [
    ("wrap", Action::Wrap, 0, Refusal::NotInHouse),
    ("unwrap", Action::Unwrap, 0, Refusal::NotInHouse),
    ("refusal", Action::Wrap, 1, Refusal::Stale),
];

fn decode_status(bytes: &[u8]) -> TestResult<CommandStatus> {
    match u32::from_be_bytes(bytes.try_into()?) {
        1 => Ok(CommandStatus::Accepted),
        2 => Ok(CommandStatus::Rejected),
        3 => Ok(CommandStatus::DuplicateReplay),
        4 => Ok(CommandStatus::DuplicateOutcomeExpired),
        code => Err(format!("unknown command status {code}").into()),
    }
}

fn request(action: Action, revision: u64) -> FeatureCommand {
    FeatureCommand {
        capability: 207,
        kind: wire::COMMAND_WRAP,
        payload: Request {
            action,
            item: [0; 16],
            expected_revision: revision,
            acl_revision: 0,
            position: [32_370, 32_241, 7],
        }
        .encode(),
    }
}

fn apply_reply(command: &FeatureCommand, status: CommandStatus, payload: &[u8]) -> Panel {
    apply_result(
        command,
        GatedCommandResult {
            command_id: 1,
            server_sequence: 1,
            status,
            payload: payload.to_vec(),
        },
    )
}

fn apply_result(command: &FeatureCommand, result: GatedCommandResult) -> Panel {
    let mut panel = Panel {
        selected: true,
        pending: true,
        pending_payload: command.payload.clone(),
        ..Panel::default()
    };
    apply(&mut panel, command, &result);
    assert!(!panel.pending && panel.pending_payload.is_empty());
    panel
}

fn replay_probes(capture: &Path, expected_digest: &str) -> TestResult {
    use sha2::{Digest, Sha256};

    let mut digest = Sha256::new();
    let mut previous = None;
    for (key, action, revision, refusal) in PROBES {
        let mut read = |suffix: &str| -> TestResult<Vec<u8>> {
            let bytes = std::fs::read(capture.join(format!("i10-{key}-{suffix}")))?;
            digest.update((bytes.len() as u64).to_be_bytes());
            digest.update(&bytes);
            Ok(bytes)
        };
        let command = FeatureCommand {
            capability: wire::CAPABILITY_HOUSE_FURNITURE_WRAP_V1,
            kind: wire::COMMAND_WRAP,
            payload: read("request.bin")?,
        };
        let metadata = String::from_utf8(read("exchange.txt")?)?;
        let status_bytes = read("status.bin")?;
        let payload = read("reply.bin")?;
        let mut lines = metadata.lines();
        let session = lines
            .next()
            .and_then(|line| line.strip_prefix("session="))
            .filter(|value| !value.is_empty())
            .ok_or("missing session")?;
        let command_id = lines
            .next()
            .and_then(|line| line.strip_prefix("command_id="))
            .ok_or("missing command id")?
            .parse::<u64>()?;
        let server_sequence = lines
            .next()
            .and_then(|line| line.strip_prefix("server_sequence="))
            .ok_or("missing server sequence")?
            .parse::<u64>()?;
        if command_id == 0 || server_sequence == 0 || lines.next().is_some() {
            return Err(format!("{key}: invalid exchange identifiers").into());
        }
        if let Some((prior_session, prior_command, prior_sequence)) = &previous
            && (prior_session != session
                || command_id <= *prior_command
                || server_sequence <= *prior_sequence)
        {
            return Err(format!("{key}: exchange does not continue the captured session").into());
        }
        previous = Some((session.to_owned(), command_id, server_sequence));
        let decoded = Request::decode(&command.payload)
            .ok_or_else(|| format!("{key}: invalid furniture request"))?;
        // The live row supplies the item, access revision and position from its own setup.
        assert_eq!(decoded.action, action, "{key} request action");
        if key == "refusal" {
            assert!((1..u64::MAX).contains(&decoded.expected_revision));
            assert_ne!(decoded.item, [0; 16]);
            assert_ne!(decoded.acl_revision, 0);
        } else {
            assert_eq!(
                decoded.expected_revision, revision,
                "{key} request revision"
            );
        }
        let status = decode_status(&status_bytes)?;
        assert_eq!(status, CommandStatus::Rejected, "{key} command status");
        let reply =
            Reply::decode(&payload).ok_or_else(|| format!("{key}: invalid furniture reply"))?;
        if reply != Reply::Refused(refusal) {
            return Err(format!("{key}: expected {refusal:?}, got {reply:?}").into());
        }
        let panel = apply_result(
            &command,
            GatedCommandResult {
                command_id,
                server_sequence,
                status,
                payload,
            },
        );
        let expected_text = match refusal {
            Refusal::NotInHouse => "House furniture\r\nEnter your house first",
            Refusal::Stale => {
                "House furniture\r\nFurniture or house access changed. Refresh the list"
            }
            other => return Err(format!("{key}: no panel oracle for {other:?}").into()),
        };
        assert_eq!(
            oteryn_client_ui::house_furniture_wrap::panel_text(&panel),
            expected_text,
            "{key} panel text",
        );
        assert!(panel.catalogue.is_none());
    }
    if digest
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>()
        != expected_digest
    {
        return Err("I10 capture does not match the live exchange digest".into());
    }
    Ok(())
}

#[test]
fn e2e_i10_rejects_not_in_house_for_the_stale_probe() -> TestResult {
    let capture = tempfile::tempdir()?;
    let path = capture.path();
    for (index, (key, action, revision, _)) in PROBES.into_iter().enumerate() {
        let mut decoded =
            Request::decode(&request(action, revision).payload).ok_or("invalid request fixture")?;
        if key == "refusal" {
            decoded.item = [1; 16];
            decoded.acl_revision = 1;
        }
        let sequence = index + 1;
        std::fs::write(
            path.join(format!("i10-{key}-exchange.txt")),
            format!("session=fixture\ncommand_id={sequence}\nserver_sequence={sequence}\n"),
        )?;
        std::fs::write(
            path.join(format!("i10-{key}-request.bin")),
            decoded.encode(),
        )?;
        std::fs::write(
            path.join(format!("i10-{key}-status.bin")),
            (CommandStatus::Rejected as u32).to_be_bytes(),
        )?;
        std::fs::write(
            path.join(format!("i10-{key}-reply.bin")),
            Reply::Refused(Refusal::NotInHouse).encode(),
        )?;
    }
    let Err(error) = replay_probes(path, "") else {
        return Err("replay accepted NotInHouse for the stale probe".into());
    };
    assert_eq!(
        error.to_string(),
        "refusal: expected Stale, got Refused(NotInHouse)"
    );
    std::fs::write(
        path.join("i10-refusal-reply.bin"),
        Reply::Refused(Refusal::Stale).encode(),
    )?;
    let Err(error) = replay_probes(path, "wrong-live-digest") else {
        return Err("replay accepted an unbound capture".into());
    };
    assert_eq!(
        error.to_string(),
        "I10 capture does not match the live exchange digest"
    );

    std::fs::write(
        path.join("i10-refusal-exchange.txt"),
        "session=other-session\ncommand_id=3\nserver_sequence=3\n",
    )?;
    let Err(error) = replay_probes(path, "") else {
        return Err("replay accepted a mixed-session capture".into());
    };
    assert_eq!(
        error.to_string(),
        "refusal: exchange does not continue the captured session"
    );
    Ok(())
}

#[test]
#[ignore = "requires a live I10 capture and its digest"]
fn e2e_i10_replays_wrap_unwrap_and_stale_refusals() -> TestResult {
    let Some(capture) = std::env::var_os("E2E_ALL_CAPTURE_DIR") else {
        println!("I10_REPLAY_CAPTURE_REQUIRED");
        return Err("I10 live capture directory required".into());
    };
    let digest = std::env::var("NODE_BOOT_I10_CAPTURE_DIGEST")?;
    replay_probes(&PathBuf::from(capture), &digest)?;
    println!("I10_REPLAY_CAPTURE_OK digest={digest}");
    Ok(())
}

#[test]
fn furniture_reply_feedback_requires_pending_command() -> TestResult {
    assert_eq!(
        refusal_feedback(Refusal::NotInHouse),
        "Enter your house first"
    );
    assert_eq!(
        refusal_feedback(Refusal::Stale),
        "Furniture or house access changed. Refresh the list"
    );

    // The same refusal bytes on an accepted command are not a refusal, and a committed reply on a
    // rejected command is not a success.
    let command = request(Action::Wrap, 0);
    let refusal = Reply::Refused(Refusal::NotInHouse).encode();
    assert_eq!(
        apply_reply(&command, CommandStatus::Accepted, &refusal).feedback,
        "Invalid furniture response"
    );
    assert_eq!(
        apply_reply(
            &command,
            CommandStatus::Rejected,
            &Reply::Committed(7).encode()
        )
        .feedback,
        "Invalid furniture response"
    );
    assert_eq!(
        apply_reply(
            &command,
            CommandStatus::Accepted,
            &Reply::Committed(7).encode()
        )
        .feedback,
        "Furniture updated (revision 7). Refresh the list"
    );
    // Truncated and unknown replies are invalid.
    for payload in [&[][..], &[7], &[0, 1]] {
        assert_eq!(
            apply_reply(&command, CommandStatus::Rejected, payload).feedback,
            "Invalid furniture response"
        );
    }

    // A reply for a different request than the pending one changes nothing.
    let mut panel = Panel {
        selected: true,
        pending: true,
        pending_payload: request(Action::Unwrap, 0).payload,
        ..Panel::default()
    };
    apply(
        &mut panel,
        &command,
        &GatedCommandResult {
            command_id: 1,
            server_sequence: 1,
            status: CommandStatus::Rejected,
            payload: refusal,
        },
    );
    assert!(panel.pending && panel.feedback.is_empty());
    Ok(())
}
