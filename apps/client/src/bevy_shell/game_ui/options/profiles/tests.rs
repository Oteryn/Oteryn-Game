
use super::*;
type TestResult = Result<(), Box<dyn std::error::Error>>;

fn press(app: &mut App, action: Action) {
    let button = app.world_mut().spawn(action).observe(activate).id();
    app.world_mut().trigger(Activate { entity: button });
}

#[test]
fn manual_mode_survives_chat_selection_until_auto_switch_is_enabled() -> TestResult {
    let mut app = super::super::tests::app(Page::GeneralHotkeys, None)?;
    press(&mut app, Action::AutoSwitch(false));
    press(&mut app, Action::Chat(true));
    let manual = |app: &App| {
        app.world()
            .non_send::<HostOwner>()
            .preferences_draft()
            .map(|p| p.manual_hotkey_profile)
    };
    assert_eq!(manual(&app), Some(true));
    press(&mut app, Action::AutoSwitch(true));
    assert_eq!(manual(&app), Some(false));
    Ok(())
}

#[test]
fn hotkey_sets_add_select_and_chat_mode_apply_and_route_keys() -> TestResult {
    let fixture = tempfile::tempdir()?;
    let path = fixture.path().join("bevy-options-sets.json");
    let result = (|| -> TestResult {
        let mut app = super::super::tests::app(Page::GeneralHotkeys, Some(path.clone()))?;
        app.world_mut()
            .spawn((NameField, EditableText::new("Hunt")));
        press(&mut app, Action::Add);
        press(&mut app, Action::Chat(false));
        let draft = app
            .world()
            .non_send::<HostOwner>()
            .preferences_draft()
            .cloned()
            .ok_or("draft")?;
        assert_eq!(draft.hotkey_contexts.selected, "Hunt");
        assert!(draft.hotkey_contexts.presets.contains_key("Default"));
        assert!(!draft.hotkey_contexts.chat_on);
        press(&mut app, Action::Select("Default".into()));
        app.world_mut().non_send_mut::<HostOwner>().apply(true);
        let stored = crate::play::SettingsState::new(Some(path.clone())).preferences;
        assert_eq!(stored.hotkey_contexts.selected, "Default");
        assert_eq!(stored.hotkey_contexts.presets.len(), 2);
        assert!(!stored.hotkey_contexts.chat_on);
        // Removing the last set is refused and leaves the draft as it was.
        let mut app = super::super::tests::app(Page::GeneralHotkeys, Some(path.clone()))?;
        for _ in 0..2 {
            press(&mut app, Action::Remove);
            press(&mut app, Action::ConfirmRemove);
        }
        let owner = app.world().non_send::<HostOwner>();
        assert_eq!(
            owner
                .preferences_draft()
                .ok_or("draft")?
                .hotkey_contexts
                .presets
                .len(),
            1
        );
        assert_eq!(
            owner.settings.feedback,
            "Invalid preferences or conflicting key binding"
        );
        Ok(())
    })();
    fixture.close()?;
    result
}
