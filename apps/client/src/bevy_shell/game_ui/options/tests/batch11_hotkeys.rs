//! Key chords given to actions with the pointer and the keyboard in the whole client.
use crate::{
    bevy_shell::{
        click_harness::{
            Client, SIZES, TestResult, options_page::named, player_keys::button_captioned, scenario,
        },
        owner::HostOwner,
    },
    play::{CustomAction, UtilityAction},
};
use bevy::{
    input::{ButtonState, keyboard::Key},
    prelude::*,
};

/// Opens the store window.
const STORE_CHORD: &str = "CTRL+SHIFT+S";
const STORE: &str = "0154-store-open";
/// Opens the market window; it has no chord of its own.
const MARKET: &str = "0063-market-open";
const NEXT_PRESET: &str = "CTRL+SHIFT+F9";

#[derive(Debug, PartialEq)]
struct Opened {
    store: bool,
    market: bool,
}
const ONLY_STORE: Opened = Opened {
    store: true,
    market: false,
};
const ONLY_MARKET: Opened = Opened {
    store: false,
    market: true,
};

/// The windows that the chord opens; they are closed again.
fn opened(client: &mut Client, chord: &str) -> TestResult<Opened> {
    client.press_chord(chord)?;
    let link = client.link()?;
    let opened = Opened {
        store: link.store_panel().open,
        market: link.market_panel().open,
    };
    link.store_set_open(false);
    link.market_set_open(false);
    client.app.update();
    Ok(opened)
}

fn preset(client: &Client) -> String {
    let owner = client.app.world().non_send::<HostOwner>();
    owner.settings.preferences.hotkey_contexts.selected.clone()
}

/// The field below this label.
fn field_below(app: &mut App, label: &str) -> Option<Entity> {
    let world = app.world_mut();
    let (label, parent) = world
        .query::<(Entity, &Text, &ChildOf)>()
        .iter(world)
        .find_map(|(entity, text, parent)| {
            (text.0 == label).then_some((entity, parent.parent()))
        })?;
    let siblings = world.get::<Children>(parent)?;
    let at = siblings.iter().position(|child| child == label)?;
    siblings.iter().nth(at + 1)
}

/// Holds Ctrl and Shift and presses the S key.
fn press_store_keys(client: &mut Client) -> TestResult {
    let modifiers = [
        (KeyCode::ControlLeft, Key::Control),
        (KeyCode::ShiftLeft, Key::Shift),
    ];
    for (code, logical) in &modifiers {
        client.key(*code, logical.clone(), ButtonState::Pressed)?;
    }
    for state in [ButtonState::Pressed, ButtonState::Released] {
        client.key(KeyCode::KeyS, Key::Character("S".into()), state)?;
    }
    for (code, logical) in modifiers {
        client.key(code, logical, ButtonState::Released)?;
    }
    Ok(())
}

/// OTClient's key window shows "used" and keeps OK off for a key of another action
/// (`client_options/keybins.lua`, `editKeybindKeyDown`).
#[test]
fn a_captured_chord_of_another_action_is_refused_and_keeps_that_action() -> TestResult {
    scenario(|| {
        let mut client = Client::new(SIZES[0], |_, _| Ok(()))?;
        client.open_options(&["options.advanced", "options.page.CustomHotkeys"])?;
        client.option_type("the text", |app| field_below(app, "Text macro"), "test")?;
        client.option_press("Capture key", |app| button_captioned(app, "Capture key"))?;
        client.option_reads("Press a key with optional modifiers")?;
        press_store_keys(&mut client)?;
        client.option_reads("CTRL+SHIFT+S: invalid or conflicting binding; choose another key")?;
        client.option_press("Add / Save", |app| button_captioned(app, "Add / Save"))?;
        client.option_reads("Invalid or conflicting binding")?;

        // A free key is accepted in the same way.
        client.option_type(
            "the key",
            |app| field_below(app, "Key chord (for example F9)"),
            "f9",
        )?;
        client.option_press("Add / Save", |app| button_captioned(app, "Add / Save"))?;
        client.option_reads("Binding updated; Apply to persist")?;
        client.close_options()?;

        let macros: Vec<String> = {
            let owner = client.app.world().non_send::<HostOwner>();
            let hotkeys = &owner.settings.preferences.custom_hotkeys;
            hotkeys
                .iter()
                .filter(|(_, action)| matches!(action, CustomAction::Text { .. }))
                .map(|(chord, _)| chord.clone())
                .collect()
        };
        assert_eq!(macros, ["F9"]);
        assert_eq!(opened(&mut client, STORE_CHORD)?, ONLY_STORE);
        Ok(())
    })
}

/// Gives the action, found by the word, a first key on the open hotkey page.
fn give_key(client: &mut Client, (word, id): (&str, &str), chord: &str) -> TestResult {
    client.option_type(
        "the search",
        |app| named(app, "hotkeys.binding.search"),
        word,
    )?;
    client.option_click(&format!("hotkeys.binding.{id}"))?;
    client.option_type("the key", |app| named(app, "hotkeys.binding.chord"), chord)?;
    client.option_click("hotkeys.binding.primary")
}

/// Opens the hotkey page for the keys of the current chat mode.
fn open_keys(client: &mut Client) -> TestResult {
    let chat = client.link()?.preference_chat_open();
    client.open_options(&["options.page.GeneralHotkeys"])?;
    client.option_click(&format!("hotkeys.chat.{chat}"))
}

#[test]
fn a_chord_of_another_action_is_refused_on_the_hotkey_page() -> TestResult {
    scenario(|| {
        let mut client = Client::new(SIZES[0], |_, _| Ok(()))?;
        open_keys(&mut client)?;
        give_key(&mut client, ("market", MARKET), "ctrl+shift+s")?;
        client.option_reads("conflicting key binding")?;
        client.close_options()?;
        assert_eq!(opened(&mut client, STORE_CHORD)?, ONLY_STORE);

        open_keys(&mut client)?;
        give_key(&mut client, ("market", MARKET), "f2")?;
        client.option_reads("Key binding changed")?;
        client.close_options()?;
        assert_eq!(opened(&mut client, "F2")?, ONLY_MARKET);
        assert_eq!(opened(&mut client, STORE_CHORD)?, ONLY_STORE);
        Ok(())
    })
}

fn name_preset(client: &mut Client, name: &str) -> TestResult {
    client.option_type("the name", |app| named(app, "hotkeys.set.name"), name)
}

/// Each preset has its own keys (`corelib/keybind.lua`, `Keybind.selectPreset`).
#[test]
fn each_hotkey_preset_keeps_its_own_keys() -> TestResult {
    scenario(|| {
        let mut client = Client::new(SIZES[0], |owner, _| {
            let action = CustomAction::Utility {
                action: UtilityAction::NextHotkeyPreset,
            };
            owner
                .settings
                .preferences
                .assign_custom_hotkey(NEXT_PRESET, action)?;
            Ok(())
        })?;
        open_keys(&mut client)?;
        give_key(&mut client, ("market", MARKET), "f1")?;
        name_preset(&mut client, "hunt")?;
        client.option_click("hotkeys.set.add")?;
        client.option_reach("the copy", |app| named(app, "hotkeys.set.hunt"))?;
        // The copy starts with the keys of the first preset.
        give_key(&mut client, ("market", MARKET), "f2")?;
        give_key(&mut client, ("store", STORE), "f1")?;
        client.close_options()?;
        assert_eq!(preset(&client), "hunt");
        assert_eq!(opened(&mut client, "F1")?, ONLY_STORE);

        client.press_chord(NEXT_PRESET)?;
        assert_eq!(preset(&client), "Default");
        assert_eq!(opened(&mut client, "F1")?, ONLY_MARKET);
        client.press_chord(NEXT_PRESET)?;
        assert_eq!(preset(&client), "hunt");
        assert_eq!(opened(&mut client, "F1")?, ONLY_STORE);

        open_keys(&mut client)?;
        name_preset(&mut client, "boss")?;
        client.option_click("hotkeys.set.rename")?;
        client.option_reach("the new name", |app| named(app, "hotkeys.set.boss"))?;
        assert!(named(&mut client.app, "hotkeys.set.hunt").is_none());
        client.close_options()?;
        assert_eq!(preset(&client), "boss");
        assert_eq!(opened(&mut client, "F1")?, ONLY_STORE);

        open_keys(&mut client)?;
        client.option_click("hotkeys.set.remove")?;
        client.wait("the preset removed", |app| {
            named(app, "hotkeys.set.boss").is_none()
        })?;
        client.close_options()?;
        assert_eq!(preset(&client), "Default");
        assert_eq!(opened(&mut client, "F1")?, ONLY_MARKET);
        Ok(())
    })
}
