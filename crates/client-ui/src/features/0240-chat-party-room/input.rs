// CL25J: use CTRL+SHIFT+R to preserve the existing CTRL+R binding.
use oteryn_input_actions::NormalizedInputEvent;
#[must_use]
pub fn open_key(events: &[NormalizedInputEvent]) -> bool {
    crate::registered_key::pressed("0240-chat-party-room-open", events)
}
