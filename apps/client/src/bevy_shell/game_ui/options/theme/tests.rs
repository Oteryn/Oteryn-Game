
use super::*;
use crate::bevy_shell::game_ui::options::{Control, Page, activate, tests::app};
use bevy::ui_widgets::Activate;
fn rgb(v: u32) -> Color {
    Color::srgb_u8((v >> 16) as u8, (v >> 8) as u8, v as u8)
}
fn fill_of(surface: Surface, theme: InterfaceTheme) -> Color {
    sheet::embedded().style(theme, surface.role()).fill()
}

#[test]
fn classic_restores_private_frames_and_leaves_unrelated_frames_alone()
-> Result<(), Box<dyn std::error::Error>> {
    let mut app = app(Page::Interface, None)?;
    app.world_mut()
        .non_send_mut::<HostOwner>()
        .edit_preferences(|p| p.miscellaneous.interface_theme = InterfaceTheme::Oteryn);
    let images = source::ButtonImages {
        up: default(),
        down: default(),
    };
    app.insert_resource(crate::bevy_shell::ui::Skins {
        buttons: images.clone(),
        checked: default(),
        unchecked: default(),
        frame: default(),
        inset: default(),
        font: default(),
    })
    .add_systems(Update, frames);
    let root = app.world_mut().spawn((OptionsDialog, Node::default())).id();
    let scoped = app
        .world_mut()
        .spawn((source::button(images.clone(), 60.), ChildOf(root)))
        .id();
    let unrelated = app.world_mut().spawn(source::button(images, 60.)).id();
    app.update();
    assert_eq!(
        app.world()
            .get::<source::FramePalette>(scoped)
            .ok_or("missing Oteryn palette")?
            .fill,
        fill_of(Surface::Button, InterfaceTheme::Oteryn)
    );
    assert!(app.world().get::<source::FramePalette>(unrelated).is_none());
    let custom = *app
        .world()
        .get::<source::FramePalette>(scoped)
        .ok_or("custom palette")?;
    app.world_mut().entity_mut(unrelated).insert(custom);
    app.world_mut().entity_mut(scoped).insert(Checked);
    app.world_mut()
        .non_send_mut::<HostOwner>()
        .edit_preferences(|p| p.miscellaneous.interface_theme = InterfaceTheme::Soft);
    app.update();
    assert_eq!(
        app.world()
            .get::<source::FramePalette>(scoped)
            .ok_or("missing active swatch")?
            .fill,
        fill_of(Surface::Selected, InterfaceTheme::Soft)
    );
    app.world_mut()
        .non_send_mut::<HostOwner>()
        .edit_preferences(|p| p.miscellaneous.interface_theme = InterfaceTheme::Classic);
    app.update();
    assert!(app.world().get::<source::FramePalette>(scoped).is_none());
    assert!(app.world().get::<source::Frame>(scoped).is_some());
    assert!(app.world().get::<source::FramePalette>(unrelated) == Some(&custom));
    Ok(())
}

#[test]
fn preview_cancel_apply_and_reload_use_the_same_theme() -> Result<(), Box<dyn std::error::Error>> {
    let directory = tempfile::tempdir()?;
    let path = directory.path().join("prefs.json");
    let mut app = app(Page::Interface, Some(path.clone()))?;
    app.add_systems(Update, (surfaces, inks));
    let base = BackgroundColor(rgb(0x3e3e3b));
    let panel = app.world_mut().spawn((Surface::Panel, base)).id();
    let base_text = TextColor(rgb(0xece7da));
    let text = app.world_mut().spawn((Ink::Text, base_text)).id();
    let control = |app: &mut App, control| {
        let entity = app.world_mut().spawn(control).observe(activate).id();
        app.world_mut().trigger(Activate { entity });
        app.update();
    };
    control(&mut app, Control::Select("interface.theme", 1));
    assert_eq!(
        app.world().get::<BackgroundColor>(panel),
        Some(&BackgroundColor(rgb(0xe6ebe4)))
    );
    assert_eq!(
        app.world().get::<TextColor>(text),
        Some(&TextColor(rgb(0x24352f)))
    );
    control(&mut app, Control::Cancel);
    assert_eq!(app.world().get::<BackgroundColor>(panel), Some(&base));
    assert_eq!(
        app.world().get::<TextColor>(text),
        Some(&TextColor(
            Ink::Text.color(sheet::embedded(), InterfaceTheme::Classic)
        ))
    );
    app.world_mut().non_send_mut::<HostOwner>().open_graphics();
    let generation = app.world().non_send::<HostOwner>().generation();
    app.world_mut()
        .resource_mut::<super::super::OptionsState>()
        .generation = Some(generation);
    control(&mut app, Control::Select("interface.theme", 2));
    control(&mut app, Control::Apply);
    let mut restored = crate::play::SettingsState::new(Some(path));
    assert_eq!(
        restored.preferences.miscellaneous.interface_theme,
        InterfaceTheme::Classic
    );
    restored.select_character(Some([1; 16]));
    assert_eq!(
        restored.preferences.miscellaneous.interface_theme,
        InterfaceTheme::Classic
    );
    restored.select_character(None);
    assert_eq!(
        restored.preferences.miscellaneous.interface_theme,
        InterfaceTheme::Classic
    );
    assert_eq!(
        app.world().get::<BackgroundColor>(panel),
        Some(&BackgroundColor(rgb(0x3e3e3b)))
    );
    Ok(())
}

fn sources(path: &std::path::Path, found: &mut Vec<std::path::PathBuf>) -> std::io::Result<()> {
    for entry in std::fs::read_dir(path)? {
        let path = entry?.path();
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        if name.contains("tests") {
            continue;
        }
        if path.is_dir() {
            sources(&path, found)?;
        } else if name.ends_with(".rs") {
            found.push(path);
        }
    }
    Ok(())
}

/// The transparent `BackgroundColor::default()` and the toolkit's `source::TEXT_COLOR` stay.
#[test]
fn entry_screens_hold_no_literal_colours() -> Result<(), Box<dyn std::error::Error>> {
    let shell = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/bevy_shell");
    let mut files = vec![shell.join("login.rs"), shell.join("selection.rs")];
    sources(&shell.join("login"), &mut files)?;
    sources(&shell.join("selection"), &mut files)?;
    let kit = shell.join("../../../../crates/client-kit/src/bevy_shell");
    files.push(kit.join("login_state.rs"));
    sources(&kit.join("login_state"), &mut files)?;
    assert!(files.len() > 15, "the source folders moved");
    let mut literals = Vec::new();
    for file in files {
        for (number, line) in std::fs::read_to_string(&file)?.lines().enumerate() {
            // `Color::` names a colour, `BackgroundColor::` and `BorderColor::` do not.
            let named = line
                .match_indices("Color::")
                .any(|(at, _)| !line[..at].ends_with(|c: char| c.is_alphanumeric() || c == '_'));
            let built = [
                "srgb",
                "Srgb",
                "LinearRgba",
                "linear_rgb",
                "Hsla",
                "Hsva",
                "Hwba",
                "Laba",
                "Lcha",
                "Oklab",
                "Oklch",
                "Xyza",
                "hsl",
                "palettes::",
                "ColorStop",
                "LinearGradient",
                "RadialGradient",
                "ConicGradient",
            ]
            .iter()
            .any(|word| line.contains(word));
            if named || built {
                literals.push(format!("{}:{}", file.display(), number + 1));
            }
        }
    }
    assert!(literals.is_empty(), "literal colours: {literals:#?}");
    Ok(())
}
