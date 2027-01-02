use oteryn_input_actions::NormalizedInputEvent;

/// Ctrl+Alt+Shift+A opens Animus Mastery. Repeated presses and other chords do not query.
pub fn open_key(events: &[NormalizedInputEvent]) -> bool {
    crate::registered_key::pressed("0168-animus-mastery-open", events)
}
