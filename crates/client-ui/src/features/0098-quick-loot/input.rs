use oteryn_input_actions::NormalizedInputEvent;
pub fn open_key(events: &[NormalizedInputEvent]) -> bool {
    crate::registered_key::pressed("0098-quick-loot-open", events)
}

/// Loot nearby containers without opening the configuration panel.
pub fn nearby_key(events: &[NormalizedInputEvent]) -> bool {
    crate::registered_key::pressed("0098-quick-loot-nearby", events)
}
