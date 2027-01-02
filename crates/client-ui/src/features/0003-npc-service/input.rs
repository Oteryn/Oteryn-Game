use oteryn_input_actions::NormalizedInputEvent;
/// Ctrl+Shift+X talks to the selected NPC.
pub fn open_key(events: &[NormalizedInputEvent]) -> bool {
    crate::registered_key::pressed("0003-npc-service-open", events)
}
