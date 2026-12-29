// oteryn-choice: CTRL+SHIFT+U opens this local panel; text focus is handled by the shell.
use oteryn_input_actions::NormalizedInputEvent;
pub fn open_key(events: &[NormalizedInputEvent]) -> bool {
    crate::registered_key::pressed("0287-actor-spell-catalog-open", events)
}
/// ALT+L is the ToggleSpellListWidget hotkey: it opens the spell list, or closes it when shown.
pub fn toggle_key(events: &[NormalizedInputEvent]) -> bool {
    crate::registered_key::pressed("0287-actor-spell-catalog-toggle", events)
}
