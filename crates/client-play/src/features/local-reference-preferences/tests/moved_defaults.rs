use crate::play::{
    CustomAction, PreferenceInput, PreferenceStore, ReferencePreferences, preference_bindings,
};
use oteryn_input_actions::{ButtonState, NormalizedInputEvent};
use serde_json::json;

type Result<T = ()> = std::result::Result<T, Box<dyn std::error::Error>>;

const ANIMUS: &str = "0168-animus-mastery-open";
const ANIMUS_KEY: &str = "CTRL+ALT+SHIFT+A";
const LENS_KEY: &str = "CTRL+ALT+SHIFT+G";

/// Loads a file with every default and these changes, as the client does at its start.
fn load(
    version: u32,
    edit: impl FnOnce(&mut serde_json::Value) -> Result,
) -> Result<ReferencePreferences> {
    let mut file = serde_json::to_value(ReferencePreferences::default())?;
    file["schema_version"] = version.into();
    file["ui_scale"] = 150.into();
    edit(&mut file)?;
    let folder = tempfile::tempdir()?;
    let path = folder.path().join("preferences.json");
    std::fs::write(&path, serde_json::to_vec(&file)?)?;
    Ok(PreferenceStore::load(path)?.preferences().clone())
}

/// What the custom hotkeys do with a press of `chord`.
fn pressed(preferences: &ReferencePreferences, chord: &str) -> Result<Vec<CustomAction>> {
    let (code, modifiers) = super::parse_action_chord(chord).ok_or("chord")?;
    let mut input = PreferenceInput::default();
    input.route(
        preferences,
        &[NormalizedInputEvent::Key {
            code,
            modifiers,
            state: ButtonState::Pressed,
            repeat: false,
        }],
    )?;
    Ok(input.take_custom_actions())
}

fn key_of(preferences: &ReferencePreferences, id: &str) -> Result<String> {
    let bindings = preference_bindings()?;
    let binding = bindings
        .iter()
        .find(|binding| binding.id == id)
        .ok_or("binding")?;
    Ok(preferences.binding_chord(binding).to_owned())
}

#[test]
fn a_text_on_the_new_animus_key_keeps_its_key_and_the_other_settings() -> Result {
    let text = CustomAction::Text {
        text: "hi".into(),
        send: true,
    };
    // The first files of version 2 had the earlier Animus key as well.
    for version in [1, 2] {
        let loaded = load(version, |file| {
            file["custom_hotkeys"][ANIMUS_KEY] = json!({"kind":"text","text":"hi","send":true});
            Ok(())
        })?;
        assert_eq!(loaded.ui_scale, 150, "version {version}");
        assert_eq!(pressed(&loaded, ANIMUS_KEY)?, std::slice::from_ref(&text));
        assert_ne!(key_of(&loaded, ANIMUS)?, ANIMUS_KEY, "version {version}");
    }
    Ok(())
}

#[test]
fn a_binding_on_the_new_animus_key_stays_there() -> Result {
    let loaded = load(1, |file| {
        file["keybindings"] = json!({"0009-highscores-open": ANIMUS_KEY});
        Ok(())
    })?;
    assert_eq!(key_of(&loaded, "0009-highscores-open")?, ANIMUS_KEY);
    let animus = key_of(&loaded, ANIMUS)?;
    assert!(!animus.is_empty() && animus != ANIMUS_KEY, "{animus}");
    Ok(())
}

#[test]
fn a_bar_slot_on_a_new_default_key_still_answers_to_it() -> Result {
    for (chord, id) in [(ANIMUS_KEY, ANIMUS), ("CTRL+B", "0017-battle-toggle")] {
        let loaded = load(1, |file| {
            file["action_keys"] = json!({"7": chord});
            Ok(())
        })?;
        assert_eq!(
            pressed(&loaded, chord)?,
            [CustomAction::ActionBar { slot: 8 }],
            "{chord}"
        );
        assert_ne!(key_of(&loaded, id)?, chord);
    }
    Ok(())
}

#[test]
fn a_saved_profile_on_a_new_default_key_still_loads() -> Result {
    let mut loaded = load(1, |file| {
        file["hotkey_profiles"] = json!({"Knight": {}});
        file["custom_hotkey_profiles"] =
            json!({"Knight": {ANIMUS_KEY: {"kind":"text","text":"exura","send":true}}});
        Ok(())
    })?;
    loaded.load_hotkey_profile("Knight")?;
    assert_eq!(pressed(&loaded, ANIMUS_KEY)?.len(), 1);
    Ok(())
}

#[test]
fn the_lens_help_does_not_take_a_key_of_the_player() -> Result {
    let loaded = load(1, |file| {
        let hotkeys = file["custom_hotkeys"].as_object_mut().ok_or("hotkeys")?;
        hotkeys.remove(LENS_KEY);
        hotkeys.insert(
            "CTRL+T".into(),
            json!({"kind":"utility","action":"open_help_channel"}),
        );
        hotkeys.insert(
            "CTRL+H".into(),
            json!({"kind":"utility","action":"toggle_lens_help"}),
        );
        file["keybindings"] = json!({"0009-highscores-open": LENS_KEY});
        Ok(())
    })?;
    assert_eq!(loaded.ui_scale, 150);
    assert_eq!(key_of(&loaded, "0009-highscores-open")?, LENS_KEY);
    assert!(!loaded.custom_hotkeys.contains_key(LENS_KEY));
    assert_eq!(
        loaded.custom_hotkeys.get("CTRL+H"),
        Some(&CustomAction::Utility {
            action: crate::play::UtilityAction::OpenHelpChannel
        })
    );
    Ok(())
}

#[test]
fn an_older_file_gets_the_key_of_the_character_list_unless_the_player_uses_it() -> Result {
    let without = |file: &mut serde_json::Value| -> Result {
        let hotkeys = file["custom_hotkeys"].as_object_mut().ok_or("hotkeys")?;
        hotkeys.remove("CTRL+G").ok_or("the default")?;
        Ok(())
    };
    let change = CustomAction::Utility {
        action: crate::play::UtilityAction::ChangeCharacter,
    };
    let loaded = load(5, |file| {
        file["hotkey_profiles"] = json!({"Knight": {}});
        without(file)
    })?;
    assert_eq!(pressed(&loaded, "CTRL+G")?, std::slice::from_ref(&change));
    let mut knight = loaded.clone();
    knight.load_hotkey_profile("Knight")?;
    assert_eq!(pressed(&knight, "CTRL+G")?, [change]);

    // The player had moved the guild away and gave its key to the highscores.
    let own = load(5, |file| {
        file["keybindings"] = json!({
            "0040-guild-open": "CTRL+SHIFT+F9",
            "0009-highscores-open": "CTRL+G",
        });
        without(file)
    })?;
    assert_eq!(key_of(&own, "0009-highscores-open")?, "CTRL+G");
    assert!(pressed(&own, "CTRL+G")?.is_empty());
    let current = load(6, without)?;
    assert!(
        pressed(&current, "CTRL+G")?.is_empty(),
        "a key taken away since then stays away"
    );
    Ok(())
}

#[test]
fn the_marks_of_the_npcs_are_on_once_and_stay_off_after_that() -> Result {
    assert!(ReferencePreferences::default().hud_npc_icons);
    for (version, shown) in [(1, true), (3, true), (4, false)] {
        let loaded = load(version, |file| {
            file["hud_npc_icons"] = false.into();
            Ok(())
        })?;
        assert_eq!(loaded.hud_npc_icons, shown, "version {version}");
    }
    Ok(())
}

#[test]
fn the_old_default_size_of_the_console_letters_becomes_the_new_one() -> Result {
    let size = |version: u32, px: u16| -> Result<u16> {
        let loaded = load(version, |file| {
            file["console_font_px"] = px.into();
            Ok(())
        })?;
        Ok(loaded.console_font_px)
    };
    assert_eq!(ReferencePreferences::default().console_font_px, 11);
    assert_eq!(size(4, 14)?, 11);
    assert_eq!(size(4, 20)?, 20, "a chosen size stays");
    assert_eq!(size(5, 14)?, 14, "a size chosen since then stays");
    Ok(())
}

#[test]
fn a_bar_slot_past_the_last_number_is_refused_and_does_not_end_the_client() {
    let loaded = load(1, |file| {
        file["action_keys"] = json!({(usize::MAX.to_string()): ANIMUS_KEY});
        Ok(())
    });
    assert!(loaded.is_err());
}
