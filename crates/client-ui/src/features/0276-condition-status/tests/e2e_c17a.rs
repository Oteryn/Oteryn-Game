//! Replays the live C17a condition replies through the client panel.

use super::*;

#[test]
#[ignore = "requires the fresh C17a node-boot capture"]
fn replay_haste_and_strong_haste_condition_payloads() -> Result<(), Box<dyn std::error::Error>> {
    let directory =
        std::env::var_os("E2E_ALL_CAPTURE_DIR").ok_or("C17a capture directory missing")?;
    let directory = std::path::Path::new(&directory);
    let mut panel = ConditionStatusPanel {
        selected: true,
        ..ConditionStatusPanel::default()
    };

    for name in ["c17a-haste.bin", "c17a-strong-haste.bin"] {
        let payload = std::fs::read(directory.join(name))?;
        assert_eq!(request(&mut panel), Some(Vec::new()));
        assert!(panel.finish(true, &payload));
        let snapshot = panel
            .snapshot
            .as_ref()
            .ok_or("C17a panel has no snapshot")?;
        let [haste] = snapshot.conditions.as_slice() else {
            return Err("C17a panel must show exactly one condition".into());
        };
        assert_eq!((haste.icon, haste.sub_id), (13, 0));
        assert!(haste.remaining_ms > 0);
        let seconds = (haste.remaining_ms + 999) / 1_000;
        assert_eq!(panel_text(&panel), format!("» Haste: {seconds}s\r\n"));
    }
    let expired = std::fs::read(directory.join("c17a-expired.bin"))?;
    assert_eq!(request(&mut panel), Some(Vec::new()));
    assert!(panel.finish(true, &expired));
    assert_eq!(panel_text(&panel), "No active conditions");
    Ok(())
}
