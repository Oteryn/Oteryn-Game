//! Key chords given to actions with the pointer and the keyboard in the whole client.
use crate::{
    bevy_shell::{
        click_harness::{
            Client, SIZES, TestResult,
            options_page::named,
            player_keys::{PlayerKey, button_captioned},
            scenario,
        },
        owner::HostOwner,
    },
    play::CustomAction,
};
use bevy::{
    input::{ButtonState, keyboard::Key},
    prelude::*,
    ui::Checked,
    window::{MonitorSelection, PrimaryWindow, WindowMode},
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

/// While a key is captured, Enter is only the answer: the options stay open and
/// tell that the chat keeps this key.
#[test]
fn enter_can_be_captured_for_a_custom_hotkey() -> TestResult {
    scenario(|| {
        let mut client = Client::new(SIZES[0], |_, _| Ok(()))?;
        client.open_options(&["options.advanced", "options.page.CustomHotkeys"])?;
        for (key, chord) in [
            (PlayerKey::ENTER, "ENTER: invalid or conflicting"),
            (
                PlayerKey::KEYPAD_ENTER,
                "NUMPADENTER: invalid or conflicting",
            ),
        ] {
            client.option_press("Capture key", |app| button_captioned(app, "Capture key"))?;
            client.option_reads("Press a key with optional modifiers")?;
            client.player_key(key)?;
            let owner = client.app.world().non_send::<HostOwner>();
            assert!(owner.preferences_draft().is_some(), "{chord} closed them");
            client.option_reads(chord)?;
        }
        Ok(())
    })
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
        client.option_reads("Binding updated")?;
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

/// Presses the last key of the chord while its Ctrl and Shift are held.
fn press_keys(client: &mut Client, (code, name): (KeyCode, Key), modified: bool) -> TestResult {
    let modifiers = [
        (KeyCode::ControlLeft, Key::Control),
        (KeyCode::ShiftLeft, Key::Shift),
    ];
    let held = if modified { &modifiers[..] } else { &[] };
    for (code, logical) in held {
        client.key(*code, logical.clone(), ButtonState::Pressed)?;
    }
    for state in [ButtonState::Pressed, ButtonState::Released] {
        client.key(code, name.clone(), state)?;
    }
    for (code, logical) in held {
        client.key(*code, logical.clone(), ButtonState::Released)?;
    }
    Ok(())
}

/// Gives the action, found by the word, a first key on the open hotkey page: the player selects
/// the action and presses the key.
fn give_key(client: &mut Client, (word, id): (&str, &str), chord: &str) -> TestResult {
    let key = match chord {
        "F6" => (KeyCode::F6, Key::F6),
        "F7" => (KeyCode::F7, Key::F7),
        "F9" => (KeyCode::F9, Key::F9),
        STORE_CHORD => (KeyCode::KeyS, Key::Character("S".into())),
        NEXT_PRESET => (KeyCode::F9, Key::F9),
        _ => return Err(format!("no keys for {chord}").into()),
    };
    client.option_type(
        "the search",
        |app| named(app, "hotkeys.binding.search"),
        word,
    )?;
    client.option_click(&format!("hotkeys.binding.{id}"))?;
    press_keys(client, key, chord.starts_with("CTRL+SHIFT+"))?;
    client.option_reads(chord)?;
    client.option_click("hotkeys.binding.primary")
}

/// Opens the hotkey page for the keys of the current chat mode.
fn open_keys(client: &mut Client) -> TestResult {
    let chat = client.link()?.preference_chat_open();
    client.open_options(&["options.page.GeneralHotkeys"])?;
    client.option_click(&format!("hotkeys.chat.{chat}"))
}

#[test]
fn a_pressed_chord_of_another_action_is_refused_on_the_hotkey_page() -> TestResult {
    scenario(|| {
        let mut client = Client::new(SIZES[0], |_, _| Ok(()))?;
        open_keys(&mut client)?;
        give_key(&mut client, ("market", MARKET), STORE_CHORD)?;
        client.option_reads("already in use: Open Store.")?;
        client.close_options()?;
        assert_eq!(opened(&mut client, STORE_CHORD)?, ONLY_STORE);

        open_keys(&mut client)?;
        give_key(&mut client, ("market", MARKET), "F7")?;
        client.option_reads("Key binding changed")?;
        client.close_options()?;
        assert_eq!(opened(&mut client, "F7")?, ONLY_MARKET);
        assert_eq!(opened(&mut client, STORE_CHORD)?, ONLY_STORE);
        Ok(())
    })
}

/// "Clear" of OTClient's key window takes the first key of the action away.
#[test]
fn an_action_can_be_left_without_a_first_key() -> TestResult {
    scenario(|| {
        let mut client = Client::new(SIZES[0], |_, _| Ok(()))?;
        open_keys(&mut client)?;
        client.option_type(
            "the search",
            |app| named(app, "hotkeys.binding.search"),
            "store",
        )?;
        client.option_click(&format!("hotkeys.binding.{STORE}"))?;
        client.option_click("hotkeys.binding.clear_first")?;
        client.option_reads("Key binding changed")?;
        client.close_options()?;
        client.press_chord(STORE_CHORD)?;
        client.app.update();
        assert!(
            !client.link()?.store_panel().open,
            "the old key still works"
        );
        open_keys(&mut client)?;
        give_key(&mut client, ("market", MARKET), STORE_CHORD)?;
        client.option_reads("Key binding changed")?;
        client.close_options()?;
        assert_eq!(opened(&mut client, STORE_CHORD)?, ONLY_MARKET);
        Ok(())
    })
}

/// `editKeybindKeyDown` grabs the keyboard: the key that the player gives to an action does not
/// also do what it did before.
#[test]
fn a_key_pressed_for_a_picked_action_does_nothing_in_the_game() -> TestResult {
    scenario(|| {
        let mut client = Client::new(SIZES[0], |_, _| Ok(()))?;
        open_keys(&mut client)?;
        client.option_type(
            "the search",
            |app| named(app, "hotkeys.binding.search"),
            "market",
        )?;
        client.option_click(&format!("hotkeys.binding.{MARKET}"))?;
        client.app.update();
        client.press_chord(STORE_CHORD)?;
        client.app.update();
        assert!(
            !client.link()?.store_panel().open,
            "the key opened a window"
        );
        client.close_options()?;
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
        let mut client = Client::new(SIZES[0], |_, _| Ok(()))?;
        open_keys(&mut client)?;
        let next = ("next hotkey preset", "utility-next-hotkey-preset");
        give_key(&mut client, next, NEXT_PRESET)?;
        give_key(&mut client, ("market", MARKET), "F6")?;
        name_preset(&mut client, "hunt")?;
        client.option_click("hotkeys.set.add")?;
        client.option_reach("the copy", |app| named(app, "hotkeys.set.hunt"))?;
        // The copy starts with the keys of the first preset.
        give_key(&mut client, ("market", MARKET), "F7")?;
        give_key(&mut client, ("store", STORE), "F6")?;
        client.close_options()?;
        assert_eq!(preset(&client), "hunt");
        assert_eq!(opened(&mut client, "F6")?, ONLY_STORE);

        client.press_chord(NEXT_PRESET)?;
        assert_eq!(preset(&client), "Default");
        assert_eq!(opened(&mut client, "F6")?, ONLY_MARKET);
        client.press_chord(NEXT_PRESET)?;
        assert_eq!(preset(&client), "hunt");
        assert_eq!(opened(&mut client, "F6")?, ONLY_STORE);

        open_keys(&mut client)?;
        name_preset(&mut client, "boss")?;
        client.option_click("hotkeys.set.rename")?;
        client.option_reach("the new name", |app| named(app, "hotkeys.set.boss"))?;
        assert!(named(&mut client.app, "hotkeys.set.hunt").is_none());
        client.close_options()?;
        assert_eq!(preset(&client), "boss");
        assert_eq!(opened(&mut client, "F6")?, ONLY_STORE);

        open_keys(&mut client)?;
        // `removePreset` asks first and Cancel keeps the preset.
        client.option_click("hotkeys.set.remove")?;
        client.option_reads("Do you really want to delete the preset 'boss'?")?;
        client.option_click("hotkeys.set.remove.cancel")?;
        client.wait("the question gone", |app| {
            named(app, "hotkeys.set.remove.ok").is_none()
        })?;
        client.close_options()?;
        assert_eq!(preset(&client), "boss");
        open_keys(&mut client)?;
        client.option_click("hotkeys.set.remove")?;
        client.option_click("hotkeys.set.remove.ok")?;
        client.wait("the preset removed", |app| {
            named(app, "hotkeys.set.boss").is_none()
        })?;
        client.close_options()?;
        assert_eq!(preset(&client), "Default");
        assert_eq!(opened(&mut client, "F6")?, ONLY_MARKET);
        Ok(())
    })
}

/// `Keybind.newPreset` starts with the default keys, and the name is taken without its spaces
/// (`okPresetWindow` in `client_options/keybins.lua`).
#[test]
fn a_new_preset_starts_with_the_default_keys() -> TestResult {
    scenario(|| {
        let mut client = Client::new(SIZES[0], |_, _| Ok(()))?;
        open_keys(&mut client)?;
        give_key(&mut client, ("store", STORE), "F6")?;
        for (index, name) in [
            "one", "two", "three", "four", "five", "six", "seven", "eight",
        ]
        .into_iter()
        .enumerate()
        {
            name_preset(&mut client, &format!("{name} "))?;
            // The first one is new, the others are its copies.
            let button = if index == 0 { "new" } else { "add" };
            client.option_click(&format!("hotkeys.set.{button}"))?;
            let id = format!("hotkeys.set.{name}");
            client.option_reach("the preset", |app| named(app, &id))?;
        }
        client.close_options()?;
        assert_eq!(preset(&client), "eight");
        assert_eq!(opened(&mut client, STORE_CHORD)?, ONLY_STORE);
        Ok(())
    })
}

/// `Keybind.resetKeybindsToDefault(presetName)` touches the shown preset only.
#[test]
fn reset_keeps_the_keys_of_the_other_presets() -> TestResult {
    scenario(|| {
        let mut client = Client::new(SIZES[0], |_, _| Ok(()))?;
        open_keys(&mut client)?;
        give_key(&mut client, ("market", MARKET), "F6")?;
        name_preset(&mut client, "hunt")?;
        client.option_click("hotkeys.set.add")?;
        client.option_reach("the copy", |app| named(app, "hotkeys.set.hunt"))?;
        client.option_click("options.reset")?;
        client.close_options()?;
        assert_eq!(preset(&client), "hunt");
        assert_ne!(opened(&mut client, "F6")?, ONLY_MARKET, "hunt was reset");
        open_keys(&mut client)?;
        client.option_click("hotkeys.set.Default")?;
        client.close_options()?;
        assert_eq!(preset(&client), "Default");
        assert_eq!(opened(&mut client, "F6")?, ONLY_MARKET, "Default was not");
        Ok(())
    })
}

/// A window that a key opens beside the options answers its own buttons and Escape.
#[test]
fn windows_opened_by_a_key_beside_the_options_can_be_used_and_closed() -> TestResult {
    scenario(|| {
        let mut client = Client::new(SIZES[0], |_, _| Ok(()))?;
        open_keys(&mut client)?;
        give_key(&mut client, ("market", MARKET), "F6")?;
        client.close_options()?;
        client.open_options(&["options.advanced", "options.page.Controls"])?;
        for escape in [false, true] {
            client.press_chord("F6")?;
            assert!(client.link()?.market_panel().open);
            client.wait("the Market", |app| button_captioned(app, "Close").is_some())?;
            if escape {
                client.player_key(PlayerKey::ESCAPE)?;
            } else {
                client.click("Close", |app| button_captioned(app, "Close"))?;
            }
            assert!(!client.link()?.market_panel().open, "escape: {escape}");
            client.wait("the Market gone", |app| {
                button_captioned(app, "Close").is_none()
            })?;
        }
        client.press_chord("CTRL+Z")?;
        assert!(client.link()?.player_report_panel().bug.open);
        client.wait("the bug report", |app| {
            button_captioned(app, "Details").is_some()
        })?;
        client.player_key(PlayerKey::ESCAPE)?;
        assert!(!client.link()?.player_report_panel().bug.open);
        // The options themselves stay open under both windows.
        assert!(client.app.world().non_send::<HostOwner>().modal_active());
        client.close_options()
    })
}

fn window_mode(app: &mut App) -> Option<WindowMode> {
    let world = app.world_mut();
    world
        .query_filtered::<&Window, With<PrimaryWindow>>()
        .single(world)
        .ok()
        .map(|window| window.mode)
}

/// OTClient's "Toggle Fullscreen" is Ctrl+Shift+F and flips the option.
#[test]
fn the_fullscreen_key_changes_the_window_and_the_option() -> TestResult {
    const KEY: &str = "CTRL+SHIFT+F";
    scenario(|| {
        let mut client = Client::new(SIZES[0], |_, _| Ok(()))?;

        // The letter alone stays with the chat.
        for chord in ["F", "SHIFT+F"] {
            client.press_chord(chord)?;
            client.app.update();
            assert_eq!(window_mode(&mut client.app), Some(WindowMode::Windowed));
        }
        client.press_chord(KEY)?;
        let full = WindowMode::BorderlessFullscreen(MonitorSelection::Current);
        client.wait("the full screen", |app| window_mode(app) == Some(full))?;
        client.open_options(&["options.advanced", "options.page.Graphics"])?;
        client.option_reach("the ticked option", |app| {
            named(app, "graphics.fullscreen")
                .filter(|option| app.world().get::<Checked>(*option).is_some())
        })?;
        client.close_options()?;
        client.press_chord(KEY)?;
        client.wait("the window again", |app| {
            window_mode(app) == Some(WindowMode::Windowed)
        })
    })
}

/// A utility key works in both chat modes, so the store has to give its key away in each first.
#[test]
fn a_utility_key_is_refused_while_a_window_has_it_in_one_chat_mode() -> TestResult {
    const FULLSCREEN: (&str, &str) = ("fullscreen", "utility-toggle-fullscreen");
    const SHOP: (&str, &str) = ("store", STORE);
    scenario(|| {
        let mut client = Client::new(SIZES[0], |_, _| Ok(()))?;
        open_keys(&mut client)?;
        give_key(&mut client, FULLSCREEN, STORE_CHORD)?;
        client.option_reads("already in use: Open Store.")?;
        // A utility key works in both chat modes, so a free key in this one is not enough.
        give_key(&mut client, SHOP, "F9")?;
        client.option_reads("Key binding changed")?;
        give_key(&mut client, FULLSCREEN, STORE_CHORD)?;
        client.option_reads("already in use.")?;
        let chat = client.link()?.preference_chat_open();
        client.option_click(&format!("hotkeys.chat.{}", !chat))?;
        give_key(&mut client, SHOP, "F9")?;
        client.option_reads("Key binding changed")?;
        client.option_click(&format!("hotkeys.chat.{chat}"))?;
        give_key(&mut client, FULLSCREEN, STORE_CHORD)?;
        client.option_reads("Key binding changed")?;
        client.close_options()?;
        client.press_chord(STORE_CHORD)?;
        let full = WindowMode::BorderlessFullscreen(MonitorSelection::Current);
        client.wait("the full screen", |app| window_mode(app) == Some(full))
    })
}
