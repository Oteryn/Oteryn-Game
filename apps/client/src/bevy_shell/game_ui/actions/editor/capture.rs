//! The "Edit Hotkey" window shows every chord the player presses (`logics/ActionHotkeys.lua`);
//! Edit::Key saves the last one.
use super::*;
use crate::play::ChordUse;

pub(super) fn reserved(chord: &str) -> bool {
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

pub(in crate::bevy_shell::game_ui) fn chord(held: &ButtonInput<KeyCode>) -> Option<String> {
    use KeyCode::*;
    let modifiers = [
        (ControlLeft, ControlRight, "CTRL+"),
        (ShiftLeft, ShiftRight, "SHIFT+"),
        (AltLeft, AltRight, "ALT+"),
        (SuperLeft, SuperRight, "SUPER+"),
    ];
    let mut keys = held
        .get_just_pressed()
        .filter(|key| !modifiers.iter().any(|(l, r, _)| *key == l || *key == r));
    let key = keys.next()?;
    // Never pick a random member of an unordered set of simultaneous presses.
    if keys.next().is_some() {
        return None;
    }
    let mut out = String::new();
    for (left, right, name) in modifiers {
        if held.pressed(left) || held.pressed(right) {
            out.push_str(name);
        }
    }
    let raw = crate::bevy_shell::input::side_buttons::key_name(*key);
    out.push_str(
        raw.strip_prefix("KEY")
            .or_else(|| raw.strip_prefix("DIGIT"))
            .unwrap_or(&raw),
    );
    Some(out)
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
        slot_binding(slot)
            .and_then(|binding| owner.settings.preferences.chord_use(binding.id, &value))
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

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn modifier_alone_and_simultaneous_keys_never_pick_a_binding() {
        let mut keys = ButtonInput::default();
        keys.press(KeyCode::ControlRight);
        assert!(chord(&keys).is_none());
        keys.press(KeyCode::Digit3);
        assert_eq!(chord(&keys).as_deref(), Some("CTRL+3"));
        keys.press(KeyCode::KeyA);
        assert!(chord(&keys).is_none());
        let mut buttons = ButtonInput::default();
        buttons.press(KeyCode::ShiftLeft);
        buttons.press(KeyCode::F35);
        assert_eq!(chord(&buttons).as_deref(), Some("SHIFT+MOUSE5"));
        for key in ["ARROWLEFT", "KEYPAD7", "NUMPAD3", "ALT+F4", "ENTER"] {
            assert!(reserved(key));
        }
        for key in ["NUMPAD5", "SHIFT+F2", "CTRL+ARROWLEFT"] {
            assert!(!reserved(key));
        }
    }

    #[test]
    fn menu_captures_the_chord_without_editing_search_or_casting() -> super::super::tests::TestResult
    {
        use super::super::super::tests::{fixture, secondary_click, slot};
        let (mut app, mut commands) = fixture()?;
        app.init_resource::<ButtonInput<KeyCode>>();
        let owner = app.world().non_send::<HostOwner>();
        let link = &owner.play.as_ref().ok_or("play")?.link;
        assert!(link.bar_gesture(BarGesture::Configure {
            bar: 0,
            dock: crate::play::BarDock::Bottom,
            enabled: true,
            locked: false,
        }));
        app.update();
        let tile = slot(&mut app, 0)?;
        app.world_mut().trigger(secondary_click(tile));
        app.update();
        let entity = app
            .world_mut()
            .query::<(Entity, &MenuEntry)>()
            .iter(app.world())
            .find_map(|(e, entry)| (entry.choice == MenuChoice::EditHotkey).then_some(e))
            .ok_or("hotkey menu")?;
        app.world_mut().trigger(Activate { entity });
        app.update();
        {
            let mut keys = app.world_mut().resource_mut::<ButtonInput<KeyCode>>();
            keys.press(KeyCode::ShiftLeft);
            keys.press(KeyCode::F12);
        }
        app.update();
        let fields = app
            .world_mut()
            .query::<(&Field, &EditableText)>()
            .iter(app.world())
            .map(|(field, text)| (field.0, text.value().to_string()))
            .collect::<std::collections::BTreeMap<_, _>>();
        assert_eq!(fields[&3], "SHIFT+F12");
        assert!(fields[&0].is_empty());
        assert!(commands.try_recv().is_err());
        Ok(())
    }
}
