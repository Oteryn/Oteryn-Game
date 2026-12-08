use super::recovery_can_complete;

#[test]
fn failed_quest_entry_keeps_task_board_recovery_pending() {
    assert!(!recovery_can_complete(false));
    assert!(recovery_can_complete(true));
}
