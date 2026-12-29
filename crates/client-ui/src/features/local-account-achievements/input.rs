use oteryn_input_actions::NormalizedInputEvent;
/// Ctrl+Shift+A opens account achievements; repeat never sends a query.
pub fn open_key(events: &[NormalizedInputEvent]) -> bool {
    crate::registered_key::pressed("local-account-achievements-keybindings", events)
}
