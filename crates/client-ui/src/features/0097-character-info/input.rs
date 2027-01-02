use oteryn_input_actions::NormalizedInputEvent;
pub fn open_key(events: &[NormalizedInputEvent]) -> bool {
    crate::registered_key::pressed("0097-character-info-open", events)
}

pub fn titles_key(events: &[NormalizedInputEvent]) -> bool {
    crate::registered_key::pressed("0097-character-info-titles-open", events)
}
