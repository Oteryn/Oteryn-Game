use super::*;
use crate::{
    bevy_shell::{login, owner::HostOwner, preview_selection, selection, ui},
    play::InterfaceTheme,
};
use bevy::{asset::AssetPlugin, input_focus::InputFocus};
use std::time::Instant;
type TestResult = Result<(), Box<dyn std::error::Error>>;

/// The login screen and the character picker with sample data, without a window.
fn entry_screens() -> Result<App, Box<dyn std::error::Error>> {
    let mut owner = HostOwner::new(None)?;
    owner.settings.preferences.miscellaneous.interface_theme = InterfaceTheme::Oteryn;
    preview_selection::open(&mut owner);
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        AssetPlugin::default(),
        oteryn_client_ui_bevy::GlobalUiPlugin,
    ))
    .init_asset::<Font>()
    .init_asset::<Image>()
    .init_resource::<InputFocus>()
    .insert_non_send(owner)
    .add_systems(Startup, (ui::setup, login::setup, selection::setup).chain())
    .add_systems(
        Update,
        (selection::poll, login::project, selection::project).chain(),
    );
    super::super::install(&mut app);
    app.update();
    app.update();
    Ok(app)
}
fn fill(app: &mut App, name: &str) -> Result<Color, String> {
    app.world_mut()
        .query::<(&Name, &BackgroundColor)>()
        .iter(app.world())
        .find_map(|(id, fill)| (id.as_str() == name).then_some(fill.0))
        .ok_or_else(|| format!("{name} is absent"))
}
/// The embedded file with one plain fill for each of the given roles.
fn edited(fills: &[(&str, &str, [u8; 3])]) -> Result<String, Box<dyn std::error::Error>> {
    let mut file: serde_json::Value = serde_json::from_str(super::super::sheet::EMBEDDED)?;
    for (theme, role, color) in fills {
        file[theme][role]["fill"] = serde_json::json!(color);
    }
    Ok(file.to_string())
}

#[test]
fn an_edited_theme_file_repaints_login_and_selection() -> TestResult {
    let directory = tempfile::tempdir()?;
    let path = directory.path().join("theme.json");
    let mut app = entry_screens()?;
    assert_eq!(fill(&mut app, "login.window")?, Color::srgb_u8(54, 56, 63));
    assert_eq!(
        fill(&mut app, "selection.window")?,
        Color::srgb_u8(53, 53, 53)
    );
    let wait = |app: &mut App, login: Color, picker: Color| -> TestResult {
        let deadline = Instant::now() + Duration::from_secs(20);
        while fill(app, "login.window")? != login || fill(app, "selection.window")? != picker {
            if Instant::now() >= deadline {
                return Err("the screens kept their old colours".into());
            }
            std::thread::yield_now();
            app.update();
        }
        Ok(())
    };
    std::fs::write(
        &path,
        edited(&[
            ("oteryn", "login_card", [1, 2, 3]),
            ("oteryn", "selection_panel", [4, 5, 6]),
        ])?,
    )?;
    watch(&mut app, path.clone());
    wait(&mut app, Color::srgb_u8(1, 2, 3), Color::srgb_u8(4, 5, 6))?;

    // The soft theme covers the picker panel with the shared panel role, edits included.
    app.world_mut()
        .non_send_mut::<HostOwner>()
        .settings
        .preferences
        .miscellaneous
        .interface_theme = InterfaceTheme::Soft;
    app.update();
    assert_eq!(
        fill(&mut app, "selection.window")?,
        Color::srgb_u8(0xe6, 0xeb, 0xe4)
    );
    std::fs::write(
        &path,
        edited(&[
            ("soft", "login_card", [7, 8, 9]),
            ("soft", "panel", [10, 11, 12]),
            ("oteryn", "selection_panel", [13, 14, 15]),
        ])?,
    )?;
    wait(
        &mut app,
        Color::srgb_u8(7, 8, 9),
        Color::srgb_u8(10, 11, 12),
    )?;
    app.world_mut()
        .non_send_mut::<HostOwner>()
        .settings
        .preferences
        .miscellaneous
        .interface_theme = InterfaceTheme::Oteryn;
    app.update();
    assert_eq!(
        fill(&mut app, "selection.window")?,
        Color::srgb_u8(13, 14, 15)
    );
    Ok(())
}

#[test]
fn an_invalid_theme_file_keeps_the_last_valid_theme() -> TestResult {
    let directory = tempfile::tempdir()?;
    let path = directory.path().join("theme.json");
    let mut app = entry_screens()?;
    let inbox = Inbox::default();
    let slot = inbox.0.clone();
    app.insert_resource(inbox);
    let mut reader = Reader::new(path.clone());
    std::fs::write(&path, edited(&[("oteryn", "login_card", [1, 2, 3])])?)?;
    reader.deliver(&slot);
    app.update();
    assert_eq!(fill(&mut app, "login.window")?, Color::srgb_u8(1, 2, 3));

    let mut incomplete: serde_json::Value = serde_json::from_str(&edited(&[])?)?;
    incomplete["soft"]
        .as_object_mut()
        .ok_or("soft")?
        .remove("login_card");
    let oversized = format!("{}{}", edited(&[])?, " ".repeat(64 * 1024));
    for raw in [
        b"{".to_vec(),
        vec![0xff],
        incomplete.to_string().into_bytes(),
        oversized.into_bytes(),
    ] {
        std::fs::write(&path, &raw)?;
        // Each bad content is reported once, so it is logged once.
        assert!(matches!(reader.poll(), Some(Err(_))));
        assert!(reader.poll().is_none());
        reader.deliver(&slot);
        app.update();
        assert_eq!(fill(&mut app, "login.window")?, Color::srgb_u8(1, 2, 3));
    }
    std::fs::remove_file(&path)?;
    assert!(matches!(reader.poll(), Some(Err(_))));
    assert!(reader.poll().is_none());

    std::fs::write(&path, edited(&[("oteryn", "login_card", [4, 5, 6])])?)?;
    reader.deliver(&slot);
    app.update();
    assert_eq!(fill(&mut app, "login.window")?, Color::srgb_u8(4, 5, 6));
    Ok(())
}
