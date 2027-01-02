//! Physical key capture uses the same chord spelling as the preference dispatcher.
use super::*;
use crate::bevy_shell::{game_ui::LocksInput, ui::window_layout::WindowLayer};
use bevy::input::keyboard::KeyboardInput;

fn chord(key: KeyCode, held: &ButtonInput<KeyCode>) -> Option<String> {
    if matches!(
        key,
        KeyCode::ControlLeft
            | KeyCode::ControlRight
            | KeyCode::AltLeft
            | KeyCode::AltRight
            | KeyCode::ShiftLeft
            | KeyCode::ShiftRight
            | KeyCode::SuperLeft
            | KeyCode::SuperRight
    ) {
        return None;
    }
    let mut text = String::new();
    for (left, right, name) in [
        (KeyCode::ControlLeft, KeyCode::ControlRight, "CTRL+"),
        (KeyCode::ShiftLeft, KeyCode::ShiftRight, "SHIFT+"),
        (KeyCode::AltLeft, KeyCode::AltRight, "ALT+"),
        (KeyCode::SuperLeft, KeyCode::SuperRight, "SUPER+"),
    ] {
        if held.pressed(left) || held.pressed(right) {
            text.push_str(name);
        }
    }
    let key = crate::bevy_shell::input::side_buttons::key_name(key);
    text.push_str(
        key.strip_prefix("KEY")
            .or_else(|| key.strip_prefix("DIGIT"))
            .unwrap_or(&key),
    );
    Some(text)
}

pub(super) fn capture(
    mut keys: MessageReader<KeyboardInput>,
    held: Res<ButtonInput<KeyCode>>,
    owner: NonSend<HostOwner>,
    guard: super::super::modal::ModalGuard,
    overlays: Query<Entity, With<map_picker::Overlay>>,
    mut editors: Query<(Entity, &mut Editor)>,
    mut fields: Query<(&Field, &mut EditableText)>,
) {
    let Some((entity, mut editor)) = editors.iter_mut().next() else {
        keys.clear();
        return;
    };
    if editor.map_pick && overlays.iter().any(|overlay| guard.allows(overlay)) {
        if keys.read().any(|key| {
            key.key_code == KeyCode::Escape
                && key.state == bevy::input::ButtonState::Pressed
                && !key.repeat
        }) {
            editor.map_pick = false;
        }
        return;
    }
    if !editor.capturing {
        keys.clear();
        return;
    }
    if !guard.allows(entity)
        || editor.generation != owner.generation()
        || owner.preferences_draft().is_none()
    {
        editor.capturing = false;
        keys.clear();
        return;
    }
    for key in keys.read() {
        if key.state != bevy::input::ButtonState::Pressed || key.repeat {
            continue;
        }
        let Some(chord) = chord(key.key_code, &held) else {
            continue;
        };
        // Escape retains the surrounding Options dialog's normal Cancel behaviour.
        if key.key_code == KeyCode::Escape {
            editor.capturing = false;
            break;
        }
        for (field, mut text) in &mut fields {
            if field.0 == 0 {
                text.pending_edits.clear();
                text.pending_paste = None;
                text.editor_mut().set_text(&chord);
            }
        }
        let mut candidate = owner.preferences_draft().cloned().unwrap_or_default();
        editor.feedback = if save(
            &mut candidate,
            editor.selected.as_deref(),
            &chord,
            CustomAction::Text {
                text: "capture validation".into(),
                send: false,
            },
        )
        .is_ok()
        {
            lfmt!("Captured {}; Add / Save to assign", chord)
        } else {
            lfmt!(
                "{}: invalid or conflicting binding; choose another key",
                chord
            )
        };
        editor.capturing = false;
        break;
    }
}

/// While a chord is captured, its window takes the whole input, as the key windows of OTClient
/// grab the keyboard (`client_options/keybins.lua:188`): the captured key does nothing else.
pub(super) fn lock_input(
    mut commands: Commands,
    editors: Query<(Entity, &Editor)>,
    parents: Query<&ChildOf>,
    windows: Query<(Entity, Has<LocksInput>), With<WindowLayer>>,
) {
    let capturing = editors
        .iter()
        .find(|(_, editor)| editor.capturing)
        .and_then(|(entity, _)| {
            parents
                .iter_ancestors(entity)
                .find(|ancestor| windows.contains(*ancestor))
        });
    for (window, locked) in &windows {
        let wanted = capturing == Some(window);
        if wanted && !locked {
            commands.entity(window).try_insert(LocksInput);
        } else if locked && !wanted {
            commands.entity(window).remove::<LocksInput>();
        }
    }
}
