use oteryn_input_actions::NormalizedInputEvent;

/// Ctrl+Shift+L opens the depot panel; repeats and modified chords are ignored.
pub fn open_key(events: &[NormalizedInputEvent]) -> bool {
    crate::registered_key::pressed("0037-depot-open", events)
}
