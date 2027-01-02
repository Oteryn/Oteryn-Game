use oteryn_input_actions::NormalizedInputEvent;

/// Ctrl+Shift+W opens the Wheel panel, ignoring repeats and releases.
pub fn open_key(events: &[NormalizedInputEvent]) -> bool {
    crate::registered_key::pressed("0148-wheel-allocation-open", events)
}
