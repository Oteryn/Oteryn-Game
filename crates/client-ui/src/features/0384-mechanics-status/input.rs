use oteryn_input_actions::NormalizedInputEvent;
/// Ctrl+Alt+Shift+U opens character effects; repeats and extra modifiers do not reopen it.
pub fn open_key(events: &[NormalizedInputEvent]) -> bool {
    crate::registered_key::pressed("0384-mechanics-status-open", events)
}
