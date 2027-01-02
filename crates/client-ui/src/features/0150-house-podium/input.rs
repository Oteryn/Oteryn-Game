use oteryn_input_actions::NormalizedInputEvent;
pub fn open_key(events: &[NormalizedInputEvent]) -> bool {
    crate::registered_key::pressed("0150-house-podium-open", events)
}
