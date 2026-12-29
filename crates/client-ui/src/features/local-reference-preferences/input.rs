//! The settings action is local and remains reachable without a negotiated capability.
use oteryn_input_actions::NormalizedInputEvent;

pub fn open_key(events: &[NormalizedInputEvent]) -> bool {
    crate::registered_key::pressed("local-reference-preferences-open", events)
}
