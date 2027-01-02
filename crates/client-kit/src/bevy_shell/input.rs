//! Reuse the production winit normalizer; world pointers use the current physical viewport.
pub mod hits;
pub mod side_buttons;
use super::{
    game_ui::{modal::ModalGuard, parts::list::List},
    owner::HostOwner,
    primary_button::TakesEnter,
};
use bevy::prelude::*;
use oteryn_input_actions::NormalizedInputEvent;
/// The systems that hand the input of a frame to the game; others order themselves against it.
#[derive(SystemSet, Clone, Debug, PartialEq, Eq, Hash)]
pub struct RouteInput;

/// The chat's message field and its lines: arrows and hotkeys stay with the game while they have
/// the keyboard.
#[derive(Component)]
pub struct ChatComposer;

/// Escape closes the front window or floating pane, Enter confirms it unless the chat sends its text, and the
/// arrows step through its list: none of them may act in the game as well. A window that waits for
/// a key takes them all, as `editKeybindKeyDown` of OTClient grabs the keyboard.
pub fn belongs_to_window(
    guard: &ModalGuard,
    event: &NormalizedInputEvent,
    editor: Option<bool>,
) -> bool {
    use oteryn_input_actions::{ButtonState, Modifiers};
    let NormalizedInputEvent::Key {
        code,
        state: ButtonState::Pressed,
        modifiers,
        ..
    } = event
    else {
        return false;
    };
    if editor.is_none() && guard.captures_keys() {
        return true;
    }
    match code.get() {
        41 => guard.window_open() || editor != Some(false) && guard.front_float().is_some(),
        40 | 88 => editor != Some(true) && guard.window_open(),
        81 | 82 => *modifiers == Modifiers::NONE && guard.steps_list(),
        _ => false,
    }
}
/// Routes every event that is not the pointer's. The control with the keyboard comes first: Enter
/// activates it, and the arrows step through a list.
pub fn route_other(
    owner: &mut HostOwner,
    focus: &bevy::input_focus::InputFocus,
    (takes_enter, lists): (&Query<(), TakesEnter>, &Query<&List>),
    event: NormalizedInputEvent,
    blocked: bool,
    editor: Option<bool>,
) {
    if let Some(entity) = focus.get()
        && (takes_enter.contains(entity)
            && (oteryn_client_ui::chat::enter_key(std::slice::from_ref(&event))
                || space_key(&event))
            || lists.get(entity).is_ok_and(|list| list_takes(list, &event)))
    {
        return;
    }
    route_keyboard(owner, event, blocked, editor);
}
/// Space presses the focused control as Enter does, so its hotkey must not run as well.
fn space_key(event: &NormalizedInputEvent) -> bool {
    use oteryn_input_actions::ButtonState;
    matches!(event, NormalizedInputEvent::Key { code, state: ButtonState::Pressed, .. }
        if code.get() == 44)
}
/// Whether no Ctrl, Shift, Alt or Super is held: only then an arrow steps through a list, as
/// `bindKeyPress('Down')` of OTClient. The game turns the character or moves the map with the others.
pub fn plain_keys(keys: Option<&ButtonInput<KeyCode>>) -> bool {
    keys.is_none_or(|keys| {
        !keys.any_pressed([
            KeyCode::ControlLeft,
            KeyCode::ControlRight,
            KeyCode::ShiftLeft,
            KeyCode::ShiftRight,
            KeyCode::AltLeft,
            KeyCode::AltRight,
            KeyCode::SuperLeft,
            KeyCode::SuperRight,
        ])
    })
}
/// The arrows that move the selection of the focused list do not walk the character. The
/// release still reaches the game, which ends a walk that began before the list had the keyboard.
fn list_takes(list: &List, event: &NormalizedInputEvent) -> bool {
    use oteryn_input_actions::{ButtonState, Modifiers};
    matches!(event, NormalizedInputEvent::Key { code, state: ButtonState::Pressed, modifiers, .. }
    if *modifiers == Modifiers::NONE && match code.get() {
        79 | 80 => list.steps_sideways(),
        81 | 82 => true,
        _ => false,
    })
}
/// F10 alone opens and closes the live UI editor, so it must not mute the sound as well.
#[cfg(any(test, feature = "test-support", feature = "live-ui"))]
pub fn live_editor_key(event: &NormalizedInputEvent) -> bool {
    use oteryn_input_actions::{ButtonState, Modifiers};
    matches!(event, NormalizedInputEvent::Key { code, state: ButtonState::Pressed, modifiers, .. }
        if code.get() == 67 && *modifiers == Modifiers::NONE)
}
pub fn route_keyboard(
    owner: &mut HostOwner,
    event: NormalizedInputEvent,
    blocked: bool,
    editor: Option<bool>,
) {
    use oteryn_input_actions::Modifier;
    if !blocked
        && editor != Some(false)
        && owner.play.is_some()
        && !owner.input_locked()
        && matches!(&event, NormalizedInputEvent::Key { code, modifiers, state: oteryn_input_actions::ButtonState::Pressed, repeat: false }
            if code.get() == 55 && *modifiers == oteryn_input_actions::Modifiers::one(Modifier::Control))
    {
        owner.view_mode.cycle();
        return;
    }
    // Typing a letter in the chat must not end a held walk, so its key is dropped, not a reset.
    if !blocked && editor == Some(true) && chat_takes(owner, &event) {
        return;
    }
    owner.route_input(&[event], blocked || editor == Some(false));
}
/// Whether the chat field keeps this key press from the game. The field of the reference client
/// (`console.otui`, `shift-navigation`; `uitextedit.cpp`) takes no arrow without Shift and no
/// Escape: the character walks, turns and stops while the player writes.
fn chat_takes(owner: &HostOwner, event: &NormalizedInputEvent) -> bool {
    use crate::play::UtilityAction;
    use oteryn_input_actions::{ButtonState, KeyCode, Modifier, Modifiers};
    let NormalizedInputEvent::Key {
        code,
        modifiers,
        state: ButtonState::Pressed,
        ..
    } = event
    else {
        return false;
    };
    let preferences = &owner.settings.preferences;
    let plain = *modifiers == Modifiers::NONE;
    let shift = *modifiers == Modifiers::one(Modifier::Shift);
    let control = *modifiers == Modifiers::one(Modifier::Control);
    if *code == KeyCode::ESCAPE {
        // Escape closes an open channel dialog and stops nothing.
        return !plain
            || owner
                .play
                .as_ref()
                .is_some_and(|play| play.link.chat_panel().console.dialog.open);
    }
    match code.get() {
        // Shift with Up and Down is the chat's own history; Alt is free for turning and for the
        // action that the player gave the key to.
        79..=82 => {
            let turning = *modifiers == Modifiers::one(Modifier::Alt)
                && preferences.rotation_modifier == "ALT";
            let chosen = !shift && preferences.chosen_chord(*code, *modifiers, true);
            !(plain || control || turning || chosen)
        }
        // The field changes the channel with Tab itself, unless the player gave the key to
        // something else.
        43 if plain || shift => {
            let chord = if shift { "SHIFT+TAB" } else { "TAB" };
            !preferences.chosen_chord(*code, *modifiers, true)
                || matches!(
                    preferences.utility_of_key(chord, true),
                    Some(UtilityAction::NextChannel | UtilityAction::PreviousChannel)
                )
        }
        // Ctrl+A clears the field, Ctrl+C, X and V use the clipboard.
        4 | 6 | 25 | 27 if control => true,
        58..=69 | 104..=115 => false,
        _ => {
            !(modifiers.contains(Modifier::Control)
                || modifiers.contains(Modifier::Alt)
                || modifiers.contains(Modifier::Super))
        }
    }
}

/// Ctrl+Alt+Z opens the explored-world overview. Exact modifiers: F10 belongs to
/// audio mute and Ctrl+Alt+Shift+F10 to notification banners.
pub(super) fn satellite_key(events: &[NormalizedInputEvent]) -> bool {
    use oteryn_input_actions::{ButtonState, Modifier, Modifiers};
    let chord = Modifiers::one(Modifier::Control).with(Modifier::Alt);
    events.iter().any(|event| {
        matches!(event, NormalizedInputEvent::Key { code, state: ButtonState::Pressed, modifiers, repeat: false }
            if code.get() == 29 && *modifiers == chord)
    })
}
