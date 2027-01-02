use super::*;
use oteryn_input_actions::{ButtonState, NormalizedInputEvent};
type TestResult = Result<(), Box<dyn std::error::Error>>;

fn press(app: &mut App, action: Action) {
    let button = app.world_mut().spawn(action).observe(activate).id();
    app.world_mut().trigger(Activate { entity: button });
}
fn pressed(app: &mut App, chord: &str) {
    app.world_mut().resource_mut::<OptionsState>().chord = Some(chord.into());
}
fn key(chord: &str) -> Result<NormalizedInputEvent, String> {
    let (code, modifiers) =
        crate::play::feature_local_reference_preferences::settings::parse_action_chord(chord)
            .ok_or(format!("chord {chord}"))?;
    Ok(NormalizedInputEvent::Key {
        code,
        modifiers,
        state: ButtonState::Pressed,
        repeat: false,
    })
}

#[test]
fn rebinding_an_action_applies_saves_and_routes_the_new_chord() -> TestResult {
    let fixture = tempfile::tempdir()?;
    let path = fixture.path().join("bevy-options-keys.json");
    let result = (|| -> TestResult {
        let mut app = super::super::tests::app(Page::GeneralHotkeys, Some(path.clone()))?;
        press(&mut app, Action::Primary);
        assert_eq!(
            app.world().non_send::<HostOwner>().settings.feedback,
            localized("Choose an action first", "Najpierw wybierz akcję")
        );
        press(&mut app, Action::Pick("0165-hireling-open"));
        pressed(&mut app, "CTRL+ALT+SHIFT+F11");
        press(&mut app, Action::Primary);
        pressed(&mut app, "CTRL+ALT+SHIFT+F10");
        press(&mut app, Action::Secondary);
        let owner = app.world().non_send::<HostOwner>();
        let draft = owner.preferences_draft().ok_or("draft")?;
        assert_eq!(
            draft
                .keybindings
                .get("0165-hireling-open")
                .map(String::as_str),
            Some("CTRL+ALT+SHIFT+F11")
        );
        assert!(
            !owner
                .settings
                .preferences
                .keybindings
                .contains_key("0165-hireling-open")
        );
        app.world_mut().non_send_mut::<HostOwner>().apply(true);
        let stored = crate::play::SettingsState::new(Some(path.clone())).preferences;
        assert_eq!(
            stored
                .secondary_keybindings
                .get("0165-hireling-open")
                .map(String::as_str),
            Some("CTRL+ALT+SHIFT+F10")
        );
        // The new chords reach the feature as its own Ctrl+Shift+H; the old one is retired.
        let opened = key("CTRL+SHIFT+H")?;
        assert_eq!(
            stored.route_input(&[key("CTRL+ALT+SHIFT+F11")?])?,
            std::slice::from_ref(&opened)
        );
        assert_eq!(stored.route_input(&[key("CTRL+ALT+SHIFT+F10")?])?, [opened]);
        assert!(stored.route_input(&[key("CTRL+SHIFT+H")?])?.is_empty());
        // Default restores the registered chord.
        let mut app = super::super::tests::app(Page::GeneralHotkeys, Some(path.clone()))?;
        app.world_mut().resource_mut::<OptionsState>().binding = Some("0165-hireling-open");
        press(&mut app, Action::Default);
        let owner = app.world().non_send::<HostOwner>();
        assert_eq!(
            owner
                .preferences_draft()
                .ok_or("draft")?
                .keybindings
                .get("0165-hireling-open")
                .map(String::as_str),
            Some("CTRL+SHIFT+H")
        );
        Ok(())
    })();
    fixture.close()?;
    result
}

#[test]
fn extra_action_bar_slots_default_and_secondary_use_their_own_storage() -> TestResult {
    let fixture = tempfile::tempdir()?;
    let path = fixture.path().join("bevy-options-keys-slots.json");
    let result = (|| -> TestResult {
        let mut app = super::super::tests::app(Page::ActionBarHotkeys, Some(path.clone()))?;
        for slot in [5, 36, 450] {
            let id = keyboard_bindings()
                .into_iter()
                .find(|binding| binding.id == format!("local-spell-action-bar-spell-{slot}"))
                .ok_or("slot binding")?
                .id;
            press(&mut app, Action::Pick(id));
            pressed(&mut app, "CTRL+ALT+SHIFT+F9");
            press(&mut app, Action::Primary);
            let chord = |app: &App| -> Result<String, Box<dyn std::error::Error>> {
                let owner = app.world().non_send::<HostOwner>();
                let draft = owner.preferences_draft().ok_or("draft")?;
                let binding = keyboard_bindings()
                    .into_iter()
                    .find(|binding| binding.id == id)
                    .ok_or("binding")?;
                Ok(draft.binding_chord(&binding).to_owned())
            };
            assert_eq!(chord(&app)?, "CTRL+ALT+SHIFT+F9", "slot {slot}");
            pressed(&mut app, "CTRL+ALT+SHIFT+F8");
            press(&mut app, Action::Secondary);
            app.world_mut().non_send_mut::<HostOwner>().apply(false);
            let mut saved = crate::play::SettingsState::new(Some(path.clone()));
            assert_eq!(
                saved
                    .preferences
                    .secondary_keybindings
                    .get(id)
                    .map(String::as_str),
                Some("CTRL+ALT+SHIFT+F8")
            );
            for chord in ["CTRL+ALT+SHIFT+F9", "CTRL+ALT+SHIFT+F8"] {
                saved.input(&[key(chord)?]);
                assert!(
                    matches!(saved.take_custom_actions().as_slice(), [crate::play::CustomAction::ActionBar { slot: bound }] if *bound == slot)
                );
            }
            press(&mut app, Action::Default);
            assert_eq!(chord(&app)?, "", "slot {slot}");
            app.world_mut().non_send_mut::<HostOwner>().apply(false);
            let stored = crate::play::SettingsState::new(Some(path.clone())).preferences;
            assert!(stored.action_keys.0.is_empty(), "slot {slot}");
            assert!(stored.secondary_keybindings.is_empty(), "slot {slot}");
        }
        Ok(())
    })();
    fixture.close()?;
    result
}

#[test]
fn mouse_actions_and_dead_keys_are_not_offered_by_the_keyboard_editor() -> TestResult {
    let mut app = super::super::tests::app(Page::GeneralHotkeys, None)?;
    for id in [
        "0011-world-interaction-click",
        "0011-world-interaction-context",
        "0233-player-typing-open",
    ] {
        assert!(keyboard_bindings().iter().all(|binding| binding.id != id));
        press(&mut app, Action::Pick(id));
        pressed(&mut app, "F9");
        press(&mut app, Action::Primary);
        assert_eq!(
            app.world().non_send::<HostOwner>().settings.feedback,
            localized("Choose an action first", "Najpierw wybierz akcję")
        );
    }
    Ok(())
}
