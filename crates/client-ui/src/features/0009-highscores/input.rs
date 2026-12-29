use oteryn_input_actions::NormalizedInputEvent;
/// The highscores panel opens on the chord the player binds (Global has no default key).
pub fn open_key(events: &[NormalizedInputEvent]) -> bool {
    crate::registered_key::pressed("0009-highscores-open", events)
}
