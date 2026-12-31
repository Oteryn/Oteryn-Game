use oteryn_input_actions::NormalizedInputEvent;
/// The key of the player opens the panel; repeats and releases do not issue queries.
pub fn open_key(events: &[NormalizedInputEvent]) -> bool {
    crate::registered_key::pressed("0053-world-event-open", events)
}
