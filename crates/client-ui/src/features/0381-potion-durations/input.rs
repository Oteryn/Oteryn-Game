pub fn open_key(events: &[oteryn_input_actions::NormalizedInputEvent]) -> bool {
    crate::registered_key::pressed("0381-potion-durations-open", events)
}
