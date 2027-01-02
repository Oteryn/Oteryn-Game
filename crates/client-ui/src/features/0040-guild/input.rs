use oteryn_input_actions::NormalizedInputEvent;

/// The key of the player opens the guild panel from play.
#[must_use]
pub fn open_key(events: &[NormalizedInputEvent]) -> bool {
    crate::registered_key::pressed("0040-guild-open", events)
}
