use super::*;
use bevy::{
    asset::{AssetPlugin, RenderAssetUsages},
    render::render_resource::{Extent3d, TextureDimension, TextureFormat},
    ui_widgets::Activate,
};

fn synthetic_skins(mut skins: ResMut<Skins>, mut images: ResMut<Assets<Image>>) {
    // Original test pixels only; no client skin files enter this fixture.
    let image = images.add(Image::new_fill(
        Extent3d {
            width: 32,
            height: 32,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        &[53, 47, 41, 255],
        TextureFormat::Rgba8UnormSrgb,
        RenderAssetUsages::all(),
    ));
    skins.frame = image.clone();
    skins.inset = image.clone();
    skins.buttons = source::ButtonImages {
        up: image.clone(),
        down: image,
    };
}
fn nearest_frame(world: &World, entity: Entity) -> Option<Entity> {
    let mut next = Some(entity);
    while let Some(entity) = next {
        if world.get::<source::Frame>(entity).is_some() {
            return Some(entity);
        }
        next = world.get::<ChildOf>(entity).map(ChildOf::parent);
    }
    None
}
fn rendered_pieces(world: &World, frame: Entity) -> Vec<Entity> {
    world
        .get::<Children>(frame)
        .map(|children| {
            children
                .iter()
                .filter(|entity| {
                    world
                        .get::<ImageNode>(*entity)
                        .is_some_and(|image| image.rect.is_some() && image.color != Color::NONE)
                        && world
                            .get::<Node>(*entity)
                            .is_some_and(|node| node.display != Display::None)
                        && world
                            .get::<Visibility>(*entity)
                            .is_none_or(|visible| *visible != Visibility::Hidden)
                })
                .collect()
        })
        .unwrap_or_default()
}
#[test]
fn navigation_frame_pieces_survive_actual_page_activation() -> Result<(), Box<dyn std::error::Error>>
{
    let mut owner = HostOwner::new(None)?;
    owner.open_graphics();
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        AssetPlugin::default(),
        source::GlobalUiPlugin,
    ))
    .init_asset::<Font>()
    .init_asset::<Image>()
    .init_resource::<InputFocus>()
    .insert_non_send(owner)
    .insert_resource(OptionsState {
        page: Page::Controls,
        advanced: true,
        ..default()
    })
    .add_systems(
        Startup,
        (
            crate::bevy_shell::ui::setup,
            synthetic_skins,
            widgets::setup,
        )
            .chain(),
    )
    .add_systems(Update, projection::project);
    app.update();
    let navigation = app
        .world_mut()
        .query_filtered::<Entity, With<Navigation>>()
        .single(app.world())?;
    let frame = nearest_frame(app.world(), navigation).ok_or("navigation frame")?;
    {
        let mut computed = app
            .world_mut()
            .get_mut::<ComputedNode>(frame)
            .ok_or("computed frame")?;
        computed.size = Vec2::new(129., 400.);
        computed.inverse_scale_factor = 1.;
    }
    app.update();
    let before = rendered_pieces(app.world(), frame);
    assert_eq!(
        before.len(),
        9,
        "fixture must exercise all real frame pieces before a page change"
    );
    let target = app
        .world_mut()
        .query::<(Entity, &Control)>()
        .iter(app.world())
        .find_map(|(entity, control)| {
            matches!(control, Control::Page(Page::Graphics)).then_some(entity)
        })
        .ok_or("Graphics navigation button")?;
    app.world_mut().trigger(Activate { entity: target });
    app.update();
    assert_eq!(app.world().resource::<OptionsState>().page, Page::Graphics);
    let after = rendered_pieces(app.world(), frame);
    assert_eq!(
        after.len(),
        9,
        "page navigation must not delete the frame's rendered children"
    );
    assert_eq!(
        after, before,
        "the persistent frame pieces must survive, not be recreated to mask their deletion"
    );
    assert_eq!(
        app.world().get::<Name>(frame).map(Name::as_str),
        Some("options.navigation.frame")
    );
    Ok(())
}

#[test]
fn a_hotkey_options_request_turns_the_open_options_to_the_hotkey_page()
-> Result<(), Box<dyn std::error::Error>> {
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        AssetPlugin::default(),
        source::GlobalUiPlugin,
    ))
    .init_asset::<Font>()
    .init_asset::<Image>()
    .init_resource::<InputFocus>()
    .insert_non_send(HostOwner::new(None)?)
    .insert_resource(OptionsState::default())
    .add_systems(
        Startup,
        (
            crate::bevy_shell::ui::setup,
            synthetic_skins,
            widgets::setup,
        )
            .chain(),
    )
    .add_systems(Update, projection::project);
    app.world_mut().non_send_mut::<HostOwner>().open_graphics();
    app.update();
    let state = app.world().resource::<OptionsState>();
    assert_eq!((state.page, state.advanced), (Page::Basic, false));
    app.world_mut().non_send_mut::<HostOwner>().cancel();
    app.update();
    app.world_mut()
        .non_send_mut::<HostOwner>()
        .show_hotkey_options();
    app.update();
    let state = app.world().resource::<OptionsState>();
    assert_eq!((state.page, state.advanced), (Page::GeneralHotkeys, true));
    let hotkeys = app
        .world_mut()
        .query::<&Control>()
        .iter(app.world())
        .any(|control| matches!(control, Control::Page(Page::GeneralHotkeys)));
    assert!(hotkeys, "the advanced navigation shows the hotkey page");
    Ok(())
}

#[test]
fn a_key_the_closed_options_waited_for_is_not_waited_for_again()
-> Result<(), Box<dyn std::error::Error>> {
    let mut app = options_page(Page::GeneralHotkeys)?;
    app.world_mut().resource_mut::<OptionsState>().binding = Some("0165-hireling-open");
    app.update();
    app.world_mut().non_send_mut::<HostOwner>().cancel();
    app.update();
    app.world_mut().non_send_mut::<HostOwner>().open_graphics();
    app.update();
    assert_eq!(app.world().resource::<OptionsState>().binding, None);
    Ok(())
}

#[test]
fn typing_an_action_name_filters_the_general_hotkey_list() -> Result<(), Box<dyn std::error::Error>>
{
    let mut app = options_page(Page::GeneralHotkeys)?;
    let search = app
        .world_mut()
        .query::<(Entity, &Name)>()
        .iter(app.world())
        .find_map(|(e, name)| (name.as_str() == "hotkeys.binding.search").then_some(e))
        .ok_or("search field missing")?;
    app.world_mut()
        .get_mut::<bevy::text::EditableText>(search)
        .ok_or("search text")?
        .editor_mut()
        .set_text("HiReLiNg");
    app.update();
    let visible = app
        .world_mut()
        .query::<(&keys::Action, &Node)>()
        .iter(app.world())
        .filter_map(|(action, node)| match action {
            keys::Action::Pick(id) if node.display != Display::None => Some(*id),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert!(visible.contains(&"0165-hireling-open"));
    assert!(visible.iter().all(|id| id.contains("hireling")));
    Ok(())
}

/// "What is on F10?" finds the action of that key.
#[test]
fn typing_a_key_filters_the_general_hotkey_list() -> Result<(), Box<dyn std::error::Error>> {
    let mut app = options_page(Page::GeneralHotkeys)?;
    let search = app
        .world_mut()
        .query::<(Entity, &Name)>()
        .iter(app.world())
        .find_map(|(e, name)| (name.as_str() == "hotkeys.binding.search").then_some(e))
        .ok_or("search field missing")?;
    app.world_mut()
        .get_mut::<bevy::text::EditableText>(search)
        .ok_or("search text")?
        .editor_mut()
        .set_text("ctrl+shift+s");
    app.update();
    let visible = app
        .world_mut()
        .query::<(&keys::Action, &Node)>()
        .iter(app.world())
        .filter_map(|(action, node)| match action {
            keys::Action::Pick(id) if node.display != Display::None => Some(*id),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(visible, ["0154-store-open"]);
    Ok(())
}

pub(super) fn options_page(page: Page) -> Result<App, Box<dyn std::error::Error>> {
    let mut owner = HostOwner::new(None)?;
    owner.open_graphics();
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        AssetPlugin::default(),
        source::GlobalUiPlugin,
    ))
    .init_asset::<Font>()
    .init_asset::<Image>()
    .init_resource::<InputFocus>()
    .add_message::<bevy::input::keyboard::KeyboardInput>()
    .insert_non_send(owner);
    app.add_systems(Startup, crate::bevy_shell::ui::setup);
    install(&mut app);
    app.insert_resource(OptionsState {
        page,
        advanced: true,
        ..default()
    });
    app.update();
    Ok(app)
}

#[test]
fn open_screenshot_folder_reports_an_unusable_configured_directory()
-> Result<(), Box<dyn std::error::Error>> {
    let mut app = options_page(Page::Screenshots)?;
    let fixture = tempfile::tempdir()?;
    let file = fixture.path().join("file");
    std::fs::write(&file, b"existing")?;
    app.world_mut()
        .non_send_mut::<HostOwner>()
        .settings
        .preferences
        .screenshots
        .directory = file.to_string_lossy().into_owned();
    let button = app
        .world_mut()
        .query::<(Entity, &Name)>()
        .iter(app.world())
        .find_map(|(e, name)| (name.as_str() == "screenshots.open-folder").then_some(e))
        .ok_or("open folder button")?;
    app.world_mut().trigger(Activate { entity: button });
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while !app
        .world()
        .non_send::<HostOwner>()
        .settings
        .feedback
        .contains("Could not open screenshots folder")
        && std::time::Instant::now() < deadline
    {
        app.update();
        std::thread::yield_now();
    }
    assert!(
        app.world()
            .non_send::<HostOwner>()
            .settings
            .feedback
            .contains("Could not open screenshots folder")
    );
    Ok(())
}

#[cfg(unix)]
#[test]
fn opening_a_new_screenshot_directory_keeps_it_private() -> Result<(), Box<dyn std::error::Error>> {
    use std::os::unix::fs::PermissionsExt;
    let mut app = options_page(Page::Screenshots)?;
    let fixture = tempfile::tempdir()?;
    let folder = fixture.path().join("screens");
    app.world_mut()
        .non_send_mut::<HostOwner>()
        .settings
        .preferences
        .screenshots
        .directory = folder.to_string_lossy().into_owned();
    let button = app
        .world_mut()
        .query::<(Entity, &Name)>()
        .iter(app.world())
        .find_map(|(e, n)| (n.as_str() == "screenshots.open-folder").then_some(e))
        .ok_or("open folder")?;
    app.world_mut().trigger(Activate { entity: button });
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while !folder.exists() && std::time::Instant::now() < deadline {
        app.update();
        std::thread::yield_now();
    }
    assert_eq!(std::fs::metadata(folder)?.permissions().mode() & 0o077, 0);
    Ok(())
}

/// Presses the navigation button of `page`, which must be on screen.
fn open(app: &mut App, page: Page) -> Result<(), Box<dyn std::error::Error>> {
    let target = app
        .world_mut()
        .query::<(Entity, &Control)>()
        .iter(app.world())
        .find_map(|(entity, control)| {
            matches!(control, Control::Page(shown) if *shown == page).then_some(entity)
        })
        .ok_or_else(|| format!("no navigation button for {page:?}"))?;
    app.world_mut().trigger(Activate { entity: target });
    app.update();
    assert_eq!(app.world().resource::<OptionsState>().page, page);
    Ok(())
}

/// The navigation buttons from top to bottom with the arrow each one carries.
fn navigation(app: &mut App) -> Result<Vec<(Page, String)>, Box<dyn std::error::Error>> {
    let root = app
        .world_mut()
        .query_filtered::<Entity, With<Navigation>>()
        .single(app.world())?;
    let world = app.world();
    let children = |entity: Entity| {
        world
            .get::<Children>(entity)
            .map(|children| children.iter().collect::<Vec<_>>())
            .unwrap_or_default()
    };
    let mut shown = Vec::new();
    for button in children(root).into_iter().flat_map(children) {
        let Some(Control::Page(page)) = world.get::<Control>(button) else {
            return Err("a navigation entry without a page".into());
        };
        let arrow = children(button)
            .into_iter()
            .find(|child| {
                world
                    .get::<Name>(*child)
                    .is_some_and(|name| name.as_str() == "options.navigation.arrow")
            })
            .and_then(|child| world.get::<Text>(child))
            .map_or(String::new(), |text| text.0.clone());
        assert_eq!(
            world.get::<bevy::ui::Checked>(button).is_some(),
            arrow == "►",
            "only the open page is checked: {page:?}"
        );
        shown.push((*page, arrow));
    }
    Ok(shown)
}

fn entries(expected: &[(Page, &str)]) -> Vec<(Page, String)> {
    expected
        .iter()
        .map(|&(page, arrow)| (page, arrow.to_owned()))
        .collect()
}

#[test]
fn only_the_category_of_the_open_page_is_expanded() -> Result<(), Box<dyn std::error::Error>> {
    use Page::*;
    let mut app = options_page(Controls)?;
    assert_eq!(
        navigation(&mut app)?,
        entries(&[
            (Controls, "►"),
            (GeneralHotkeys, ""),
            (ActionBarHotkeys, ""),
            (CustomHotkeys, ""),
            (Interface, "▼"),
            (Graphics, "▼"),
            (Sound, "▼"),
            (Misc, "▼"),
        ])
    );
    open(&mut app, Interface)?;
    open(&mut app, Shortcuts)?;
    assert_eq!(
        navigation(&mut app)?,
        entries(&[
            (Controls, "▼"),
            (Interface, ""),
            (Hud, ""),
            (Console, ""),
            (GameWindow, ""),
            (ActionBars, ""),
            (Shortcuts, "►"),
            (Graphics, "▼"),
            (Sound, "▼"),
            (Misc, "▼"),
        ])
    );
    open(&mut app, Misc)?;
    assert_eq!(
        navigation(&mut app)?,
        entries(&[
            (Controls, "▼"),
            (Interface, "▼"),
            (Graphics, "▼"),
            (Sound, "▼"),
            (Misc, "►"),
            (Gameplay, ""),
            (Screenshots, ""),
            (Help, ""),
            (Diagnostics, ""),
        ])
    );
    let advanced = app
        .world_mut()
        .query::<(Entity, &Name)>()
        .iter(app.world())
        .find_map(|(entity, name)| (name.as_str() == "options.advanced").then_some(entity))
        .ok_or("advanced checkbox")?;
    app.world_mut().trigger(bevy::ui_widgets::ValueChange {
        source: advanced,
        value: false,
        is_final: true,
    });
    app.update();
    assert_eq!(
        navigation(&mut app)?,
        entries(&[
            (Basic, "►"),
            (GeneralHotkeys, ""),
            (Shortcuts, ""),
            (Help, ""),
        ])
    );
    let captions = app
        .world_mut()
        .query::<&Text>()
        .iter(app.world())
        .map(|text| text.0.clone())
        .collect::<Vec<_>>();
    assert!(captions.iter().any(|caption| caption == "Hotkeys"));
    assert!(!captions.iter().any(|caption| caption == "General Hotkeys"));
    Ok(())
}

#[test]
fn every_option_is_reachable_through_the_navigation() -> Result<(), Box<dyn std::error::Error>> {
    use Page::*;
    let mut app = options_page(Controls)?;
    let mut rows = std::collections::BTreeSet::new();
    let mut names = std::collections::BTreeSet::new();
    let mut bindings = Vec::new();
    let mut custom_editor = false;
    for pages in Page::CATEGORIES {
        for &page in pages {
            open(&mut app, page)?;
            for control in app.world_mut().query::<&Control>().iter(app.world()) {
                if let Control::Check(id) | Control::Number(id) | Control::Choice(id) = control {
                    rows.insert(*id);
                }
            }
            for name in app.world_mut().query::<&Name>().iter(app.world()) {
                names.insert(name.as_str().to_owned());
            }
            bindings.extend(
                app.world_mut()
                    .query::<&keys::Action>()
                    .iter(app.world())
                    .filter_map(|action| match action {
                        keys::Action::Pick(id) => Some(*id),
                        _ => None,
                    }),
            );
            custom_editor |= app
                .world_mut()
                .query::<&Text>()
                .iter(app.world())
                .any(|text| text.0 == "Current hotkeys:");
        }
    }
    // Every row table, whether or not the navigation still lists its page.
    for page in [
        Basic,
        Controls,
        GeneralHotkeys,
        ActionBarHotkeys,
        CustomHotkeys,
        Interface,
        Hud,
        Console,
        GameWindow,
        ActionBars,
        Shortcuts,
        Graphics,
        Effects,
        Sound,
        BattleSounds,
        UiSounds,
        Misc,
        Gameplay,
        Screenshots,
        Help,
        Diagnostics,
    ] {
        for row in metadata::rows(page) {
            assert!(rows.contains(row.id), "row {} is on no page", row.id);
        }
    }
    assert!(custom_editor, "the custom hotkey editor is on no page");
    let mut listed = crate::play::preference_bindings()
        .map_err(|error| error.to_string())?
        .into_iter()
        .filter(|binding| !binding.default_chord.starts_with("MOUSE"))
        .map(|binding| binding.id)
        .collect::<Vec<_>>();
    listed.sort_unstable();
    bindings.sort_unstable();
    assert_eq!(bindings, listed, "each key binding is on exactly one page");
    for id in [
        "hotkeys.set.add",
        "hotkeys.set.rename",
        "hotkeys.set.remove",
        "hotkeys.binding.search",
        "hotkeys.binding.chord",
        "misc.transfer.path",
        "misc.transfer.export",
        "misc.transfer.import",
        "misc.transfer.restore",
        "misc.transfer.defaults",
        "minimap.transfer-path",
        "action_bars.clear_bottom_1",
        "screenshots.open-folder",
    ] {
        assert!(names.contains(id), "{id} is on no page");
    }
    for topic in crate::play::help::Topic::ALL {
        let id = format!("misc.help.{topic:?}");
        assert!(names.contains(&id), "{id} is on no page");
    }
    Ok(())
}

#[test]
fn action_bar_hotkey_reset_keeps_the_general_bindings() -> Result<(), Box<dyn std::error::Error>> {
    let mut app = options_page(Page::ActionBarHotkeys)?;
    app.world_mut()
        .non_send_mut::<HostOwner>()
        .edit_preferences(|p| {
            for id in ["0165-hireling-open", "local-spell-action-bar-spell-1"] {
                p.keybindings.insert(id.into(), "CTRL+ALT+SHIFT+F11".into());
            }
            p.action_keys.0.insert(35, "CTRL+ALT+SHIFT+F9".into());
        });
    let reset = app
        .world_mut()
        .query::<(Entity, &Name)>()
        .iter(app.world())
        .find_map(|(entity, name)| (name.as_str() == "options.reset").then_some(entity))
        .ok_or("reset button")?;
    app.world_mut().trigger(Activate { entity: reset });
    let owner = app.world().non_send::<HostOwner>();
    let draft = owner.preferences_draft().ok_or("draft")?;
    assert!(draft.keybindings.contains_key("0165-hireling-open"));
    assert!(
        !draft
            .keybindings
            .contains_key("local-spell-action-bar-spell-1")
    );
    assert!(draft.action_keys.0.is_empty());
    Ok(())
}

#[test]
fn a_line_separates_the_footer_from_the_page() -> Result<(), Box<dyn std::error::Error>> {
    let mut app = options_page(Page::Controls)?;
    let named = |app: &mut App, id: &str| {
        app.world_mut()
            .query::<(Entity, &Name, &ChildOf)>()
            .iter(app.world())
            .find_map(|(entity, name, parent)| {
                (name.as_str() == id).then_some((entity, parent.parent()))
            })
            .ok_or_else(|| format!("missing {id}"))
    };
    let (line, panel) = named(&mut app, "options.footer.line")?;
    let (_, footer) = named(&mut app, "options.ok")?;
    let children = app.world().get::<Children>(panel).ok_or("panel")?;
    let children = children.iter().collect::<Vec<_>>();
    let at = children.iter().position(|child| *child == line);
    assert_eq!(
        at.and_then(|at| children.get(at + 1)),
        Some(&footer),
        "the line sits directly above the footer"
    );
    Ok(())
}

#[test]
fn a_checkbox_takes_effect_at_once_and_stays_after_cancel() -> Result<(), Box<dyn std::error::Error>>
{
    fn find(
        app: &mut App,
        wanted: fn(&Control) -> bool,
    ) -> Result<(Entity, bool), Box<dyn std::error::Error>> {
        app.world_mut()
            .query::<(Entity, &Control, Has<bevy::ui::Checked>)>()
            .iter(app.world())
            .find_map(|(entity, control, checked)| wanted(control).then_some((entity, checked)))
            .ok_or_else(|| "options control".into())
    }
    fn dialog(app: &mut App) -> Result<Display, Box<dyn std::error::Error>> {
        Ok(app
            .world_mut()
            .query_filtered::<&Node, With<OptionsDialog>>()
            .single(app.world())?
            .display)
    }
    let local_speech = |control: &Control| matches!(control, Control::Check("console.local"));
    let mut app = options_page(Page::Console)?;
    app.update();
    let (check, checked) = find(&mut app, local_speech)?;
    assert!(checked);
    app.world_mut().trigger(bevy::ui_widgets::ValueChange {
        source: check,
        value: false,
        is_final: true,
    });
    app.update();
    app.update();
    assert!(!find(&mut app, local_speech)?.1, "the edit is shown");

    let (cancel, _) = find(&mut app, |control| matches!(control, Control::Cancel))?;
    app.world_mut().trigger(Activate { entity: cancel });
    app.update();
    assert_eq!(dialog(&mut app)?, Display::None);
    let mut owner = app.world_mut().non_send_mut::<HostOwner>();
    assert!(!owner.settings.preferences.console.visible[0]);
    owner.open_graphics();
    app.update();
    app.update();
    assert_eq!(dialog(&mut app)?, Display::Flex);
    assert!(
        !find(&mut app, local_speech)?.1,
        "the new choice is shown again"
    );
    Ok(())
}
