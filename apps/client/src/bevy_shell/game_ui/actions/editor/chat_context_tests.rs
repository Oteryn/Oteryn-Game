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
