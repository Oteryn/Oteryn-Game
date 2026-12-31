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
fn menu_captures_the_chord_without_editing_search_or_casting() -> super::super::tests::TestResult {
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
