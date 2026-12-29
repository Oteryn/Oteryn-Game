use oteryn_input_actions::NormalizedInputEvent;

/// Ctrl+S opens the stash panel, ignoring repeats and releases.
pub fn open_key(events: &[NormalizedInputEvent]) -> bool {
    crate::registered_key::pressed("0062-stash-open", events)
}
