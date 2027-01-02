use oteryn_input_actions::NormalizedInputEvent;

/// Ctrl+K opens Skills. Repeats and extra modifiers do not reopen the panel.
pub fn open_key(events: &[NormalizedInputEvent]) -> bool {
    crate::registered_key::pressed("0274-loyalty-skills-open", events)
}
