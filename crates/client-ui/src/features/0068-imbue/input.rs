use oteryn_input_actions::NormalizedInputEvent;

/// Ctrl+I opens the imbuement panel; repeats and modified chords are ignored.
pub fn open_key(events: &[NormalizedInputEvent]) -> bool {
    crate::registered_key::pressed("0068-imbue-open", events)
}

/// Ctrl+Alt+Shift+I opens the independent time tracker.
pub fn tracker_key(events: &[NormalizedInputEvent]) -> bool {
    crate::registered_key::pressed("0068-imbue-tracker-open", events)
}
