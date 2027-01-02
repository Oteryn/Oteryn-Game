use oteryn_input_actions::NormalizedInputEvent;
#[must_use]
pub fn open_key(events: &[NormalizedInputEvent]) -> bool {
    crate::registered_key::pressed("0225-boss-difficulty-open", events)
}
