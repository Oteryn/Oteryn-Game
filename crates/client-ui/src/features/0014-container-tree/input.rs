use oteryn_input_actions::NormalizedInputEvent;
/// Ctrl+Shift+K opens the selected live ground container; repeats do not enqueue commands.
pub fn open_key(events: &[NormalizedInputEvent]) -> bool {
    crate::registered_key::pressed("0014-container-tree-ground-open", events)
}
