use oteryn_input_actions::NormalizedInputEvent;

/// Ctrl+P opens Prey. Repeats, releases and extra modifiers do not send commands.
pub fn open_key(events: &[NormalizedInputEvent]) -> bool {
    crate::registered_key::pressed("0140-prey-open", events)
}
