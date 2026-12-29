use oteryn_input_actions::NormalizedInputEvent;
/// Ctrl+Shift+N opens the notice history without sending a command.
#[must_use]
pub fn open_key(events: &[NormalizedInputEvent]) -> bool {
    crate::registered_key::pressed("0031-tutorial-notices-open", events)
}
