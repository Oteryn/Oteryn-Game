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
    let payload = std::fs::read(path.join("c16b-condition.bin"))?;
    let expected = std::fs::read_to_string(path.join("c16b-expected.txt"))?;

    let mut panel = ConditionStatusPanel {
        selected: true,
        pending: true,
        ..ConditionStatusPanel::default()
    };
    assert!(panel.finish(true, &payload));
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
    assert!(!panel.finish(false, &payload));
    assert_eq!(panel.snapshot, before);
    Ok(())
}
