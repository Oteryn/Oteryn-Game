use super::*;

#[test]
fn fury_gate_entry_level_follows_tibiawiki() {
    assert!(!fury_admitted(false, true, 61));
    assert!(!fury_admitted(true, false, 61));
    assert!(!fury_admitted(true, true, 59));
    assert!(!fury_admitted(true, true, 60));
    assert!(fury_admitted(true, true, 61));
}
