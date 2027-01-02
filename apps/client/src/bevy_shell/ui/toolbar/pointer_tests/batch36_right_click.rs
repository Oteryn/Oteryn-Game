//! `mainpanel.lua`: the right button uses a control button too, and the folded state is kept.
use super::*;
use crate::{bevy_shell::click_harness::options_page::named, play::SettingsState};

#[test]
fn the_right_button_opens_a_window_and_the_fold_survives_a_restart() -> TestResult {
    scenario(|| {
        let folder = tempfile::tempdir()?;
        let path = folder.path().join("preferences.json");
        let start = || {
            Client::new(SIZES[1], |owner, _| {
                owner.settings = SettingsState::new(Some(path.clone()));
                Ok(())
            })
        };
        let mut client = start()?;
        client.player_right_click("Options", |app| find(app, "Options"))?;
        client.wait("the options", |app| {
            app.world().non_send::<HostOwner>().modal_active()
        })?;
        drop(client);
        let mut client = start()?;
        client.click("the fold handle", |app| named(app, "Toggle top menu"))?;
        client.wait("the folded buttons", |app| {
            find(app, "Options").is_some_and(|button| hidden(app, button))
        })?;
        client.wait("the settings saved", |app| {
            !app.world()
                .non_send::<HostOwner>()
                .settings
                .preference_save_pending()
        })?;
        drop(client);
        let mut client = start()?;
        client.wait("the buttons still folded", |app| {
            find(app, "Options").is_some_and(|button| hidden(app, button))
        })?;
        Ok(())
    })
}

fn hidden(app: &App, button: Entity) -> bool {
    let world = app.world();
    let mut next = Some(button);
    while let Some(entity) = next {
        if world
            .get::<Node>(entity)
            .is_some_and(|node| node.display == Display::None)
        {
            return true;
        }
        next = world.get::<ChildOf>(entity).map(ChildOf::parent);
    }
    false
}
