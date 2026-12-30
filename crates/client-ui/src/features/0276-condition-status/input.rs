use oteryn_input_actions::NormalizedInputEvent;
/// Ctrl+Alt+Shift+C opens conditions; repeats and extra modifiers do not reopen it.
pub fn open_key(events: &[NormalizedInputEvent]) -> bool {
    crate::registered_key::pressed("0276-condition-status-open", events)
}
