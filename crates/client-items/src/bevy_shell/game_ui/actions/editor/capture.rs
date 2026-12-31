//! The "Edit Hotkey" window shows every chord the player presses (`logics/ActionHotkeys.lua`);
//! Edit::Key saves the last one.
use super::*;
use crate::{bevy_shell::game_ui::shared::chord, play::ChordUse};

pub fn reserved(chord: &str) -> bool {
    matches!(
        chord,
        "ESCAPE"
            | "ENTER"
            | "KEYPADENTER"
            | "NUMPADENTER"
            | "ALT+F4"
            | "F4+ALT"
            | "ARROWUP"
            | "ARROWDOWN"
            | "ARROWLEFT"
            | "ARROWRIGHT"
    ) || ["KEYPAD", "NUMPAD"].iter().any(|prefix| {
        matches!(
            chord.strip_prefix(*prefix),
            Some("1" | "2" | "3" | "4" | "6" | "7" | "8" | "9")
        )
    })
}

/// OTClient's warnings: a client key is refused, any other owner loses the key on "Ok".
fn warning(used: Option<ChordUse>) -> &'static str {
    match used {
        Some(ChordUse::Keybind) => "This hotkey is already in use and cannot be overwritten.",
        Some(ChordUse::ActionBar) => {
            "This hotkey is already in use in Action Bar and will be overwritten."
        }
        Some(ChordUse::Custom) => {
            "This hotkey is already in use in Hotkeys Manager and will be overwritten."
        }
        None => "",
    }
}

pub(super) fn capture(
    guard: ModalGuard,
    roots: Query<Entity, With<EditorRoot>>,
    owner: NonSend<HostOwner>,
    mut state: ResMut<EditorState>,
    keys: Option<Res<ButtonInput<KeyCode>>>,
    mut fields: Query<(&Field, &mut EditableText)>,
) {
    // The window has to be up already: the key that opened it is not its own.
    if state.kind != EditorKind::Hotkey || state.selected != state.rendered {
        return;
    }
    let Some((slot, generation)) = state.selected else {
        return;
    };
    if generation != owner.generation()
        || owner.modal_active()
        || !roots.iter().any(|root| guard.allows(root))
        || owner
            .play
            .as_ref()
            .is_none_or(|play| play.link.server_modal_active())
    {
        return;
    }
    let Some(keys) = keys else {
        return;
    };
    let value = chord(&keys);
    // Enter and Escape belong to the window; a modifier alone empties the display.
    if keys.get_just_pressed().next().is_none()
        || keys.just_pressed(KeyCode::Enter)
        || keys.just_pressed(KeyCode::NumpadEnter)
        || keys.just_pressed(KeyCode::Escape)
    {
        return;
    }
    let value = value.unwrap_or_default();
    let used = if value.is_empty() {
        None
    } else if reserved(&value) {
        Some(ChordUse::Keybind)
    } else {
        slot_binding(slot).and_then(|binding| {
            let mut prefs = owner.settings.preferences.clone();
            let chat_on = owner
                .play
                .as_ref()
                .is_some_and(|play| play.link.preference_chat_open());
            // "Ok" takes the key in the live chat mode, so the warning reads that one too.
            if assign::switches_context(&prefs, &binding, chat_on)
                && prefs.select_hotkey_context(chat_on).is_err()
            {
                return Some(ChordUse::Keybind);
            }
            prefs.chord_use(binding.id, &value)
        })
    };
    state.key_blocked = value.is_empty() || used == Some(ChordUse::Keybind);
    state.message = warning(used).into();
    for (field, mut text) in &mut fields {
        if field.0 == 3 {
            text.pending_edits.clear();
            text.pending_paste = None;
            text.editor_mut().set_text(&value);
        }
    }
}
