//! A bar key of the chat-on context leaves the chat-off key alone.
use super::*;

#[test]
fn unchanged_chat_on_binding_preserves_chat_off_shortcut() -> TestResult {
    use oteryn_input_actions::{ButtonState, KeyCode, Modifier, Modifiers, NormalizedInputEvent};

    let (mut app, mut commands) = super::super::super::tests::fixture()?;
    let generation = {
        let owner = &mut *app.world_mut().non_send_mut::<HostOwner>();
        let prefs = &mut owner.settings.preferences;
        prefs.select_hotkey_context(true)?;
        prefs.rebind("local-spell-action-bar-spell-1", "ALT+F1")?;
        prefs.action_keys.0.insert(0, "SHIFT+K".into());
        let link = &owner.play.as_ref().ok_or("play")?.link;
        owner.settings.sync_bar_actions(link);
        link.chat_set_mode(oteryn_client_ui::chat::ComposerMode::On);
        link.open_chat();
        assert!(link.preference_chat_open());
        owner.generation()
    };
    app.update();
    assert!(
        app.world_mut()
            .query::<(&super::super::super::SlotHotkey, &Text)>()
            .iter(app.world())
            .any(|(slot, text)| slot.0 == 0 && text.0 == "...+F1")
    );
    app.world_mut()
        .resource_mut::<EditorState>()
        .open_hotkey(0, generation);
    app.update();
    assert!(
        app.world_mut()
            .query::<(&Field, &EditableText)>()
            .iter(app.world())
            .any(|(field, text)| field.0 == 3 && text.value() == "ALT+F1")
    );
    let bind = control(&mut app, |edit| matches!(edit, Edit::Key))?;
    app.world_mut().trigger(Activate { entity: bind });
    assert_eq!(
        app.world().resource::<EditorState>().message,
        "Saved action assignment"
    );
    let close = control(&mut app, |edit| matches!(edit, Edit::Close))?;
    app.world_mut().trigger(Activate { entity: close });
    app.update();

    use oteryn_client_ui::chat::ComposerMode::{Off, On};
    for (mode, key, modifier, casts) in [
        (On, 14, Modifier::Shift, false),
        (On, 58, Modifier::Alt, true),
        (Off, 14, Modifier::Shift, true),
    ] {
        let code = KeyCode::new(key)?;
        let events =
            [ButtonState::Pressed, ButtonState::Released].map(|state| NormalizedInputEvent::Key {
                code,
                state,
                modifiers: Modifiers::one(modifier),
                repeat: false,
            });
        let mut owner = app.world_mut().non_send_mut::<HostOwner>();
        owner.play.as_ref().ok_or("play")?.link.chat_set_mode(mode);
        owner.route_input(&events, false);
        let play = owner.play.as_mut().ok_or("play")?;
        assert_eq!(play.view.tick(&play.link), Ok(()));
        if casts {
            assert!(matches!(commands.try_recv()?,
                crate::combat_input::PlayCommand::Combat(crate::combat_input::CombatCommand::Cast(id))
                    if id.get() == 71));
        }
        assert!(commands.try_recv().is_err());
    }
    Ok(())
}

/// The hotkey window of the first button saves this key, or "Clear" for an empty one.
fn save(app: &mut App, generation: u64, chord: &str) -> TestResult {
    app.world_mut()
        .resource_mut::<EditorState>()
        .open_hotkey(0, generation);
    app.update();
    let button = if chord.is_empty() {
        control(app, |edit| matches!(edit, Edit::ClearKey))?
    } else {
        set(app, 3, chord);
        control(app, |edit| matches!(edit, Edit::Key))?
    };
    app.world_mut().trigger(Activate { entity: button });
    assert_eq!(
        app.world().resource::<EditorState>().message,
        "Saved action assignment"
    );
    Ok(())
}

#[test]
fn a_new_or_cleared_chat_on_key_keeps_the_typing_key_of_the_chat_off_mode() -> TestResult {
    let (mut app, _commands) = super::super::super::tests::fixture()?;
    let generation = {
        let owner = &mut *app.world_mut().non_send_mut::<HostOwner>();
        let prefs = &mut owner.settings.preferences;
        prefs.select_hotkey_context(true)?;
        prefs.rebind("local-spell-action-bar-spell-1", "ALT+F1")?;
        prefs.action_keys.0.insert(0, "SHIFT+K".into());
        let link = &owner.play.as_ref().ok_or("play")?.link;
        owner.settings.sync_bar_actions(link);
        link.chat_set_mode(oteryn_client_ui::chat::ComposerMode::On);
        link.open_chat();
        owner.generation()
    };
    let binding = slot_binding(0).ok_or("binding")?;
    for chord in ["SUPER+ALT+F11", ""] {
        save(&mut app, generation, chord)?;
        let prefs = &app.world().non_send::<HostOwner>().settings.preferences;
        assert_eq!(prefs.binding_chord(&binding), chord);
        assert_eq!(
            prefs.action_keys.0.get(&0).map(String::as_str),
            Some("SHIFT+K")
        );
    }
    // The key that works in the edited mode still goes.
    let owner = app.world().non_send::<HostOwner>();
    owner
        .play
        .as_ref()
        .ok_or("play")?
        .link
        .chat_set_mode(oteryn_client_ui::chat::ComposerMode::Off);
    save(&mut app, generation, "")?;
    let prefs = &app.world().non_send::<HostOwner>().settings.preferences;
    assert!(prefs.action_keys.0.is_empty());
    Ok(())
}

/// Options shows the chat-on keys while the chat is off, and button 2 has the key only there.
#[test]
fn the_overwrite_warning_reads_the_keys_that_ok_takes() -> TestResult {
    let warned = "This hotkey is already in use in Action Bar and will be overwritten.";
    for (slot, options_show_chat_on) in [(0, true), (5, true), (5, false)] {
        let (mut app, _commands) = super::super::super::tests::fixture()?;
        app.init_resource::<ButtonInput<KeyCode>>();
        let generation = {
            let mut owner = app.world_mut().non_send_mut::<HostOwner>();
            let prefs = &mut owner.settings.preferences;
            prefs.rebind("local-spell-action-bar-spell-2", "CTRL+F2")?;
            prefs.select_hotkey_context(options_show_chat_on)?;
            owner.generation()
        };
        app.world_mut()
            .resource_mut::<EditorState>()
            .open_hotkey(slot, generation);
        app.update();
        {
            let mut keys = app.world_mut().resource_mut::<ButtonInput<KeyCode>>();
            keys.press(KeyCode::ControlLeft);
            keys.press(KeyCode::F2);
        }
        app.update();
        assert_eq!(
            app.world().resource::<EditorState>().message,
            warned,
            "slot {slot}, chat-on keys in Options: {options_show_chat_on}"
        );
    }
    Ok(())
}
