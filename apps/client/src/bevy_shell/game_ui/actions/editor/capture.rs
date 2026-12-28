//! One physical chord on the Edit Hotkey menu path. Saving still belongs to Edit::Key.
use super::*;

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

fn chord(held: &ButtonInput<KeyCode>) -> Option<String> {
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
    let raw = format!("{key:?}").to_ascii_uppercase();
    out.push_str(
        raw.strip_prefix("KEY")
            .or_else(|| raw.strip_prefix("DIGIT"))
            .unwrap_or(&raw),
    );
    Some(out)
}

pub(super) fn capture(
    guard: ModalGuard,
    roots: Query<Entity, With<EditorRoot>>,
    owner: NonSend<HostOwner>,
    mut state: ResMut<EditorState>,
    focus: Res<InputFocus>,
    keys: Option<Res<ButtonInput<KeyCode>>>,
    mut fields: Query<(&Field, &mut EditableText)>,
) {
    if !state.capture_key || state.selected != state.rendered || !state.active() {
        return;
    }
    let Some(root) = focus.get().filter(|e| roots.contains(*e)) else {
        state.capture_key = false;
        return;
    };
    if !guard.allows(root)
        || owner.modal_active()
        || !state
            .selected
            .is_some_and(|(_, generation)| generation == owner.generation())
        || owner
            .play
            .as_ref()
            .is_none_or(|play| play.link.server_modal_active())
    {
        return;
    }
    let Some(value) = keys.as_deref().and_then(chord) else {
        return;
    };
    if reserved(&value) {
        state.message = if super::super::cooldown::polish() {
            "Ten skr\u{f3}t jest zarezerwowany. Wybierz inny."
        } else {
            "This shortcut is reserved. Press a different combination."
        }
        .into();
        return;
    }
    for (field, mut text) in &mut fields {
        if field.0 == 3 {
            text.pending_edits.clear();
            text.pending_paste = None;
            text.editor_mut().set_text(&value);
            state.message = if super::super::cooldown::polish() {
                format!("{value} - zatwierd\u{17a} przyciskiem Bind key.")
            } else {
                format!("{value} - choose Bind key to save.")
            };
            state.capture_key = false;
            return;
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
