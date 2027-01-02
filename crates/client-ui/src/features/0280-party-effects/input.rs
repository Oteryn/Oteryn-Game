use oteryn_input_actions::NormalizedInputEvent;
/// Ctrl+Alt+Shift+P opens party effects.
pub fn open_key(events: &[NormalizedInputEvent]) -> bool {
    crate::registered_key::pressed("0280-party-effects-open", events)
}
