use oteryn_input_actions::NormalizedInputEvent;
pub fn open_key(events: &[NormalizedInputEvent]) -> bool {
    crate::registered_key::pressed("0179-hotkey-equip-open", events)
}

use super::HotkeyEquipPanel;
use std::num::NonZeroU32;

pub const ITEM_HOTKEY_SLOTS: usize = 12;

pub fn assign(panel: &mut HotkeyEquipPanel, slot: usize, definition: u32) -> bool {
    if slot >= ITEM_HOTKEY_SLOTS || (definition != 0 && !panel.items.contains(&definition)) {
        return false;
    }
    panel.bindings[slot] = NonZeroU32::new(definition);
    true
}
