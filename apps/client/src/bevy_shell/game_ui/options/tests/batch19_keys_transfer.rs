//! Default keys given back and the options file read again, in the whole client.
use super::super::ChoiceCaption;
use crate::{
    bevy_shell::{
        click_harness::{Client, SIZES, TestResult, options_page::named, scenario},
        owner::HostOwner,
    },
    play::SettingsState,
};
use bevy::{
    input::{ButtonState, keyboard::Key},
    prelude::*,
    ui::Checked,
};

/// The store window opens with this chord until the player gives it another one.
const STORE_CHORD: &str = "CTRL+SHIFT+S";
const STORE: &str = "hotkeys.binding.0154-store-open";
const OWN_CHORD: &str = "F7";

/// Whether the chord opens the store window; it is closed again.
fn opens_store(client: &mut Client, chord: &str) -> TestResult<bool> {
    client.press_chord(chord)?;
    let link = client.link()?;
    let open = link.store_panel().open;
    link.store_set_open(false);
    client.app.update();
    Ok(open)
}

/// Opens the hotkey page for the keys of the current chat mode.
fn open_keys(client: &mut Client) -> TestResult {
    let chat = client.link()?.preference_chat_open();
    client.open_options(&["options.page.GeneralHotkeys"])?;
    client.option_click(&format!("hotkeys.chat.{chat}"))
}

/// OTClient's key page has "Reset" for the preset (`client_options/keybins.lua`,
/// `resetActions`): each action has its default key again.
#[test]
fn reset_gives_a_rebound_action_its_default_key_again() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut client = Client::new(size, |_, _| Ok(()))?;
            assert!(opens_store(&mut client, STORE_CHORD)?);

            open_keys(&mut client)?;
            client.option_type(
                "the search",
                |app| named(app, "hotkeys.binding.search"),
                "store",
            )?;
            client.option_click(STORE)?;
            for state in [ButtonState::Pressed, ButtonState::Released] {
                client.key(KeyCode::F7, Key::F7, state)?;
            }
            client.option_click("hotkeys.binding.primary")?;
            client.option_reads("Key binding changed")?;
            client.close_options()?;
            assert!(opens_store(&mut client, OWN_CHORD)?, "{size:?}: own key");
            assert!(!opens_store(&mut client, STORE_CHORD)?, "{size:?}: old key");

            open_keys(&mut client)?;
            client.option_click("options.reset")?;
            client.close_options()?;
            assert!(
                opens_store(&mut client, STORE_CHORD)?,
                "{size:?}: the default key does nothing after Reset"
            );
            assert!(
                !opens_store(&mut client, OWN_CHORD)?,
                "{size:?}: the own key still works after Reset"
            );
        }
        Ok(())
    })
}

const CONTROLS: &str = "options.page.Controls";
const INTERFACE: &str = "options.page.Interface";
const SCHEME: &str = "controls.scheme";
const AMBIENT: &str = "graphics.ambient";
/// A list, three check boxes of two pages and a slider, each with its page.
const FIVE: [(&str, &str); 5] = [
    (CONTROLS, SCHEME),
    (CONTROLS, "controls.move_whole_stack"),
    (INTERFACE, "interface.highlight_mouse_target"),
    (INTERFACE, "interface.expiry_containers"),
    ("options.page.Effects", AMBIENT),
];

/// What the row shows: the number of a slider, the caption of a list or the tick of a check box.
fn reads(client: &mut Client, id: &str) -> TestResult<String> {
    client.option_reach(id, |app| named(app, id))?;
    if id == AMBIENT {
        return Ok(client.option_number(id)?.to_string());
    }
    let control = named(&mut client.app, id).ok_or("the control")?;
    let world = client.app.world_mut();
    let caption = world
        .query::<(&ChoiceCaption, &Text)>()
        .iter(world)
        .find_map(|(caption, text)| (caption.0 == id).then(|| text.0.clone()));
    Ok(caption.unwrap_or_else(|| world.get::<Checked>(control).is_some().to_string()))
}

/// The navigation shows the Effects page only while its category is open.
fn open(client: &mut Client, page: &str) -> TestResult {
    if page == "options.page.Effects" {
        client.option_click("options.page.Graphics")?;
    }
    client.option_click(page)
}

fn all_five(client: &mut Client) -> TestResult<Vec<String>> {
    let mut seen = Vec::new();
    for (page, id) in FIVE {
        open(client, page)?;
        seen.push(reads(client, id)?);
    }
    Ok(seen)
}

/// Picks the entry of the list, turns each check box over, moves the slider and applies it.
fn change_all(client: &mut Client, entry: usize, slide: f32) -> TestResult {
    for (page, id) in FIVE {
        open(client, page)?;
        if id == AMBIENT {
            client.option_slide(id, slide)?;
            continue;
        }
        client.option_click(id)?;
        if id == SCHEME {
            client.option_click(&format!("{id}.{entry}"))?;
        }
    }
    client.option_click("options.apply")
}

/// Types the file name on the page that moves options and clicks the button there.
fn transfer(client: &mut Client, path: &str, button: &str) -> TestResult {
    client.option_click("options.page.Misc")?;
    client.option_click("options.page.Help")?;
    client.option_type("the file", |app| named(app, "misc.transfer.path"), path)?;
    client.option_click(button)
}

/// OTClient's `client_options/options.lua` writes the options of a profile to a file and reads
/// them back; every value is the one of the file then.
#[test]
fn exported_options_come_back_with_an_import_and_stay_after_a_restart() -> TestResult {
    scenario(|| {
        let folder = tempfile::tempdir()?;
        let path = folder.path().join("preferences.json");
        let file = folder.path().join("export.json");
        let name = file.to_str().ok_or("the name of the export file")?;
        let started = || -> TestResult<Client> {
            let saved = path.clone();
            let mut client = Client::new(SIZES[1], move |owner, _| {
                owner.settings = SettingsState::new(Some(saved));
                Ok(())
            })?;
            client.open_options(&["options.advanced"])?;
            Ok(client)
        };
        let saved = |client: &mut Client| {
            client.wait("the settings saved", |app| {
                let settings = &app.world().non_send::<HostOwner>().settings;
                !settings.preference_save_pending() && !settings.preference_transfer_pending()
            })
        };

        let mut client = started()?;
        let default = all_five(&mut client)?;
        change_all(&mut client, 1, -0.5)?;
        saved(&mut client)?;
        let exported = all_five(&mut client)?;
        transfer(&mut client, name, "misc.transfer.export")?;
        client.option_reads("Options exported")?;

        change_all(&mut client, 0, 0.25)?;
        saved(&mut client)?;
        let changed = all_five(&mut client)?;
        for (((_, id), old), (new, other)) in
            FIVE.iter().zip(&default).zip(exported.iter().zip(&changed))
        {
            assert_ne!(old, new, "{id} did not change before the export");
            assert_ne!(new, other, "{id} did not change after the export");
        }

        transfer(&mut client, name, "misc.transfer.import")?;
        client.wait("the options of the file", |app| {
            let settings = &app.world().non_send::<HostOwner>().settings;
            !settings.preference_transfer_pending() && settings.feedback != "Saving preferences…"
        })?;
        assert_eq!(all_five(&mut client)?, exported, "after the import");
        client.option_click("options.apply")?;
        saved(&mut client)?;
        assert_eq!(all_five(&mut client)?, exported, "after Apply");
        drop(client);

        let mut client = started()?;
        assert_eq!(all_five(&mut client)?, exported, "after a restart");
        Ok(())
    })
}
