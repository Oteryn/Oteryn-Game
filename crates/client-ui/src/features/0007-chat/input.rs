// CTRL+SHIFT+C preserves the public-channel shortcut.
use oteryn_input_actions::{ButtonState, Modifiers, NormalizedInputEvent};
#[must_use]
pub fn open_key(events: &[NormalizedInputEvent]) -> bool {
    crate::registered_key::pressed("0007-chat-keybindings", events)
}
/// ALT+D (ShowDefaultChannel) returns the console to its default tab.
#[must_use]
pub fn default_channel_key(events: &[NormalizedInputEvent]) -> bool {
    crate::registered_key::pressed("0007-chat-default-channel", events)
}
/// Keypad Enter opens the switched-off chat, as Enter does.
#[must_use]
pub fn temporary_mode_key(events: &[NormalizedInputEvent]) -> bool {
    crate::registered_key::pressed("0007-chat-temporary-on", events)
}
/// Enter opens the switched-off chat, which then stays on (`returnDisablesChat` is off).
#[must_use]
pub fn enter_key(events: &[NormalizedInputEvent]) -> bool {
    events.iter().any(|event| matches!(event, NormalizedInputEvent::Key { code, state: ButtonState::Pressed, modifiers, repeat: false }
        if code.get() == 40 && *modifiers == Modifiers::NONE))
}
