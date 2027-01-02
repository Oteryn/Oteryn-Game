use oteryn_input_actions::NormalizedInputEvent;
/// Exiva permissions open on the chord the player binds (no default key); repeats and modified chords are ignored.
pub fn open_key(events: &[NormalizedInputEvent]) -> bool {
    crate::registered_key::pressed("0147-exiva-settings-open", events)
}
