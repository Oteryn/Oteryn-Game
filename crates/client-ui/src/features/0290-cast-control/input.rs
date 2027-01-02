// oteryn-choice: CTRL+ALT+SHIFT+S opens cast settings without gameplay input.
use oteryn_input_actions::NormalizedInputEvent;
pub fn open_key(events: &[NormalizedInputEvent]) -> bool {
    crate::registered_key::pressed("0290-cast-control-open", events)
}
