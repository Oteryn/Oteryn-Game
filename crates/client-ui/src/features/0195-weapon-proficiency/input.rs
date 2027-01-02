// CL25J: use CTRL+SHIFT+P to preserve the existing CTRL+D binding.
use oteryn_input_actions::NormalizedInputEvent;
#[must_use]
pub fn open_key(events: &[NormalizedInputEvent]) -> bool {
    crate::registered_key::pressed("0195-weapon-proficiency-open", events)
}
