use oteryn_input_actions::NormalizedInputEvent;

/// Ctrl+Alt+Shift+K opens the trained progress window.
pub fn open_key(events: &[NormalizedInputEvent]) -> bool {
    crate::registered_key::pressed("0279-skill-progress-open", events)
}
