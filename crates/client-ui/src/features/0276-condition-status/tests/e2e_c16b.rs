//! Replays SCENARIO_MATRIX C16b (Paralyze rune) through the owning client seam.
//! Payload consumer: `ConditionStatusPanel::finish` in
//! `crates/client-ui/src/features/0276-condition-status/state.rs`; projection: `panel_text` in
//! that feature's `view.rs`. The payload is the paralysed player's own condition-query reply.

use super::*;

#[test]
#[ignore = "requires the live C16b capture from node boot"]
fn replay_paralyze_condition_payload() -> Result<(), Box<dyn std::error::Error>> {
    let path = std::env::var_os("E2E_ALL_CAPTURE_DIR").ok_or("C16b live capture required")?;
    let path = std::path::Path::new(&path);
    let capture = std::fs::read(path.join("c16b-condition.bin"))?;
    let digest = std::env::var("OTERYN_C16B_CAPTURE_SHA256")?;
    let id = path
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or("capture id missing")?;
    let payload = captured_reply(&capture, &digest, id)?;
    let decoded = ConditionStatus::decode(payload).ok_or("invalid captured condition")?;
    let [condition] = decoded.conditions.as_slice() else {
        return Err("expected exactly one captured condition".into());
    };
    assert!((1..=6_000).contains(&condition.remaining_ms));
    let expected = format!(
        "≪ Paralysed: {}s\r\n",
        (condition.remaining_ms + 999) / 1000
    );

    let mut panel = ConditionStatusPanel {
        selected: true,
        pending: true,
        ..ConditionStatusPanel::default()
    };
    assert!(panel.finish(true, payload));
    let status = panel.snapshot.clone().ok_or("snapshot absent")?;
    let [condition] = status.conditions.as_slice() else {
        return Err("C16b replay expected exactly one condition".into());
    };
    assert_eq!((condition.icon, condition.sub_id), (14, 0));
    assert!(condition.remaining_ms > 0);
    assert_eq!(panel_text(&panel), expected);

    // An unusable reply is refused and leaves the last authoritative snapshot untouched.
    let before = panel.snapshot.clone();
    panel.pending = true;
    assert!(!panel.finish(true, &[1, 14]));
    assert_eq!(panel.snapshot, before);
    assert_eq!(
        panel.error,
        Some("Conditions could not be refreshed. Try Refresh.")
    );
    // A refused command also keeps the snapshot.
    panel.pending = true;
    assert!(!panel.finish(false, payload));
    assert_eq!(panel.snapshot, before);
    Ok(())
}

fn captured_reply<'a>(
    capture: &'a [u8],
    digest: &str,
    id: &str,
) -> Result<&'a [u8], Box<dyn std::error::Error>> {
    if capture_sha256(capture) != digest {
        return Err("capture digest differs from the live server log".into());
    }
    let boundary = capture
        .iter()
        .position(|byte| *byte == b'\n')
        .ok_or("capture header missing")?;
    let header = &capture[..boundary];
    let payload = &capture[boundary + 1..];
    let fields = std::str::from_utf8(header)?
        .split_ascii_whitespace()
        .collect::<Vec<_>>();
    let [capture_id, session, command, sequence] = fields.as_slice() else {
        return Err("capture identity incomplete".into());
    };
    if *capture_id != id
        || session.len() != 36
        || command.parse::<std::num::NonZeroU64>().is_err()
        || sequence.parse::<std::num::NonZeroU64>().is_err()
    {
        return Err("capture identity differs from this journey".into());
    }
    Ok(payload)
}

fn capture_sha256(capture: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(capture)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

#[test]
fn paralyze_capture_rejects_stale_run_and_changed_reply() {
    let capture = b"c16b.fresh 01234567-89ab-cdef-0123-456789abcdef 2 5\nreply";
    let digest = capture_sha256(capture);
    assert!(captured_reply(capture, &digest, "c16b.fresh").is_ok());
    assert!(captured_reply(capture, &digest, "c16b.stale").is_err());
    assert!(captured_reply(&capture[..capture.len() - 1], &digest, "c16b.fresh").is_err());
}
