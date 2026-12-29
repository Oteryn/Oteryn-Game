// oteryn-choice: an unused native chord opens the isolated room.
use oteryn_input_actions::NormalizedInputEvent;
pub fn open_key(events: &[NormalizedInputEvent]) -> bool {
    crate::registered_key::pressed("0291-cast-chat-open", events)
}
