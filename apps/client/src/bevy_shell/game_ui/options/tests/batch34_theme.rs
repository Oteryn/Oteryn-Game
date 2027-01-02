//! The interface theme picked in the Options window, in the colours of the open windows.
use super::super::OptionsDialog;
use crate::{
    bevy_shell::{
        click_harness::{Client, SIZES, TestResult, scenario},
        game_ui::hud_panes::WidgetFrame,
        owner::HostOwner,
    },
    play::SettingsState,
};
use bevy::prelude::*;
use oteryn_client_ui_bevy::{Frame, FramePalette};
use std::path::Path;

/// `panel.fill` of the themes in `resources/ui-theme.json`; the Classic windows keep the pictures
/// of their frames, so they have no solid colour.
const OTERYN: Option<[u8; 3]> = Some([32, 46, 39]);
const SOFT: Option<[u8; 3]> = Some([230, 235, 228]);
const CLASSIC: Option<[u8; 3]> = None;

fn started(path: &Path) -> TestResult<Client> {
    Client::new(SIZES[1], |owner, _| {
        owner.settings = SettingsState::new(Some(path.into()));
        Ok(())
    })
}

fn fill(palette: Option<&FramePalette>) -> Option<[u8; 3]> {
    palette.map(|palette| palette.fill.to_srgba().to_u8_array_no_alpha())
}

/// The colour of each side panel widget.
fn widgets(app: &mut App) -> Vec<Option<[u8; 3]>> {
    let world = app.world_mut();
    world
        .query_filtered::<Option<&FramePalette>, (With<Frame>, With<WidgetFrame>)>()
        .iter(world)
        .map(fill)
        .collect()
}

/// The colours of the frames in the open Options window.
fn dialog(app: &mut App) -> Vec<[u8; 3]> {
    let world = app.world_mut();
    let mut frames = world.query_filtered::<(Entity, &FramePalette), With<Frame>>();
    frames
        .iter(world)
        .filter(|(entity, _)| {
            let mut current = Some(*entity);
            while let Some(entity) = current {
                if world.get::<OptionsDialog>(entity).is_some() {
                    return true;
                }
                current = world.get::<ChildOf>(entity).map(ChildOf::parent);
            }
            false
        })
        .filter_map(|(_, palette)| fill(Some(palette)))
        .collect()
}

/// Waits until every widget has this colour.
fn painted(client: &mut Client, what: &str, wanted: Option<[u8; 3]>) -> TestResult {
    client.wait(what, |app| {
        let widgets = widgets(app);
        !widgets.is_empty() && widgets.iter().all(|colour| *colour == wanted)
    })
}

/// Waits until every widget and the Options window have this colour, and no other theme's.
fn previewed(client: &mut Client, what: &str, wanted: Option<[u8; 3]>) -> TestResult {
    painted(client, what, wanted).map_err(|error| {
        let actual = widgets(&mut client.app);
        let draft = client
            .app
            .world()
            .non_send::<HostOwner>()
            .preferences_draft()
            .map(|p| p.miscellaneous.interface_theme);
        format!("{error}; widgets {actual:?}, draft {draft:?}")
    })?;
    client
        .wait(what, |app| {
            let dialog = dialog(app);
            [OTERYN, SOFT]
                .into_iter()
                .flatten()
                .all(|panel| dialog.contains(&panel) == (wanted == Some(panel)))
        })
        .map_err(|error| format!("{error}; dialog {:?}", dialog(&mut client.app)).into())
}

/// Opens the Options window again, on the page it was closed on.
fn reopen(client: &mut Client) -> TestResult {
    client.wait("the Options window closed", |app| {
        !app.world().non_send::<HostOwner>().modal_active()
    })?;
    client.open_options(&[])?;
    client.wait("the Options window open again", |app| {
        app.world()
            .non_send::<HostOwner>()
            .preferences_draft()
            .is_some()
    })
}

#[test]
fn the_picked_theme_paints_the_open_windows_and_stays_after_cancel() -> TestResult {
    scenario(|| {
        let folder = tempfile::tempdir()?;
        let path = folder.path().join("preferences.json");
        let mut client = started(&path)?;
        painted(&mut client, "the first start in Classic", CLASSIC)?;

        client.open_options(&["options.advanced", "options.page.Interface"])?;
        previewed(&mut client, "the Options window in Classic", CLASSIC)?;
        client.option_click("interface.theme.1")?;
        previewed(&mut client, "the windows in Soft", SOFT)?;
        client.option_click("interface.theme.2")?;
        previewed(&mut client, "the windows in Classic", CLASSIC)?;
        client.option_click("options.cancel")?;
        painted(&mut client, "the old colours after Cancel", CLASSIC)?;

        reopen(&mut client)?;
        previewed(&mut client, "the old colours in the window", CLASSIC)?;
        client.option_click("interface.theme.0")?;
        previewed(&mut client, "the preview of Oteryn", OTERYN)?;
        client.option_click("options.apply")?;
        client.wait("the theme saved", |app| {
            !app.world()
                .non_send::<HostOwner>()
                .settings
                .preference_save_pending()
        })?;
        client.option_click("options.cancel")?;
        client.wait("the Options window closed", |app| {
            !app.world().non_send::<HostOwner>().modal_active()
        })?;
        painted(&mut client, "Oteryn after Apply and Cancel", OTERYN)?;
        drop(client);

        let mut client = started(&path)?;
        painted(&mut client, "Oteryn after a restart", OTERYN)
    })
}
