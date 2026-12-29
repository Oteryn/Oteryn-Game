use oteryn_input_actions::NormalizedInputEvent;
#[must_use]
pub fn open_key(events: &[NormalizedInputEvent]) -> bool {
    crate::registered_key::pressed("0117-boss-encounter-open", events)
}

#[must_use]
pub fn cooldowns_key(events: &[NormalizedInputEvent]) -> bool {
    crate::registered_key::pressed("0117-boss-encounter-cooldowns-open", events)
}
