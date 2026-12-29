use oteryn_input_actions::NormalizedInputEvent;

/// Ctrl+Alt+Shift+R opens the server's rest status panel.
pub fn open_key(events: &[NormalizedInputEvent]) -> bool {
    crate::registered_key::pressed("0277-rest-status-open", events)
}
