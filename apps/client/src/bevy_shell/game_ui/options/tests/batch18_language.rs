//! The client language, picked in the Options window, in the client that starts after it.
use crate::{
    bevy_shell::{
        click_harness::{Client, SIZES, TestResult, options_page::named, scenario},
        owner::HostOwner,
    },
    play::SettingsState,
};
use bevy::prelude::*;
use oteryn_client_ui::localization::{Language, set_default};
use std::path::Path;

/// A client process that starts in English and then reads the settings file, as the desktop
/// host does before it opens the window.
fn started(path: &Path) -> TestResult<Client> {
    set_default(Language::En);
    crate::desktop_startup::prepare(Some(path.into()), true);
    let mut client = Client::new(SIZES[1], |owner, _| {
        owner.settings = SettingsState::new(Some(path.into()));
        Ok(())
    })?;
    client.open_options(&["options.advanced", "options.page.Interface"])?;
    Ok(client)
}

/// The text on the button of a page.
fn caption(app: &mut App, page: &str) -> Option<String> {
    let button = named(app, page)?;
    let world = app.world();
    let mut open = vec![button];
    while let Some(entity) = open.pop() {
        if let Some(text) = world.get::<Text>(entity) {
            return Some(text.0.clone());
        }
        let children = world.get::<Children>(entity).into_iter().flatten();
        open.extend(children.copied().collect::<Vec<_>>().into_iter().rev());
    }
    None
}

/// Set in the process that runs the scenario: the default language belongs to the whole
/// process, so other tests of this one would read their captions in the picked language.
const CHILD: &str = "OTERYN_TEST_PICKED_LANGUAGE";
const NAME: &str = "bevy_shell::game_ui::options::tests::batch18_language::the_picked_language_captions_the_client_after_a_restart";

#[test]
fn the_picked_language_captions_the_client_after_a_restart() -> TestResult {
    if std::env::var_os(CHILD).is_none() {
        let output = std::process::Command::new(std::env::current_exe()?)
            .args(["--exact", NAME, "--nocapture"])
            .env(CHILD, "1")
            .output()?;
        let text = String::from_utf8_lossy(&output.stdout);
        let ran = output.status.success() && text.contains("1 passed");
        let errors = String::from_utf8_lossy(&output.stderr);
        return if ran {
            Ok(())
        } else {
            Err(format!("{text}{errors}").into())
        };
    }
    scenario(|| {
        let folder = tempfile::tempdir()?;
        let path = folder.path().join("preferences.json");
        for (code, graphics) in [("en", "Graphics"), ("pl", "Grafika"), ("en", "Graphics")] {
            let mut client = started(&path)?;
            client.option_click(&format!("interface.language.{code}"))?;
            client.option_click("options.ok")?;
            client.wait("the settings saved", |app| {
                let owner = app.world().non_send::<HostOwner>();
                !owner.modal_active() && !owner.settings.preference_save_pending()
            })?;
            drop(client);

            let mut client = started(&path)?;
            assert_eq!(
                caption(&mut client.app, "options.page.Graphics").as_deref(),
                Some(graphics),
                "after the choice {code}"
            );
        }
        Ok(())
    })
}
