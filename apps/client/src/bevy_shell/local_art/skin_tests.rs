use super::super::tests::{TestResult, write};
use super::*;
use bevy::asset::AssetPlugin;

fn app(root: &std::path::Path) -> App {
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, AssetPlugin::default()))
        .init_asset::<Image>()
        .insert_resource(LocalArt::at(root));
    install(&mut app);
    app
}
/// The shared pictures as `ui::setup` makes them.
fn base_of(app: &mut App) -> Result<Base, &'static str> {
    let assets = app.world().resource::<AssetServer>().clone();
    app.world_mut()
        .resource_scope(|world, mut local: Mut<LocalArt>| {
            let mut images = world
                .get_resource_mut::<Assets<Image>>()
                .ok_or("no images")?;
            Ok(base(Some(&mut *local), &mut images, &assets))
        })
}
fn file(app: &App, handle: &Handle<Image>) -> Option<String> {
    app.world()
        .resource::<AssetServer>()
        .get_path(handle.id())
        .map(|path| path.to_string())
}
fn size(app: &App, handle: &Handle<Image>) -> Option<UVec2> {
    app.world()
        .resource::<Assets<Image>>()
        .get(handle)
        .map(Image::size)
}

#[test]
fn shared_skins_take_only_the_present_pictures() -> TestResult {
    let folder = tempfile::tempdir()?;
    write(folder.path(), FRAME)?;
    write(folder.path(), CHECKED)?;
    let mut app = app(folder.path());
    let skins = base_of(&mut app)?;
    assert_eq!(size(&app, &skins.frame), Some(UVec2::new(104, 117)));
    // One state alone would mix two looks, so the check box stays built in.
    assert_eq!(file(&app, &skins.checked).as_deref(), Some(CHECKED.file));
    assert_eq!(file(&app, &skins.inset).as_deref(), Some(INSET.file));
    assert_eq!(size(&app, &skins.buttons.up), Some(UVec2::new(32, 20)));
    Ok(())
}

#[test]
fn a_panel_without_a_title_uses_the_frame_without_its_title_rows() -> TestResult {
    let folder = tempfile::tempdir()?;
    write(folder.path(), FRAME)?;
    let mut app = app(folder.path());
    let window = base_of(&mut app)?.frame;
    let titled = app
        .world_mut()
        .spawn(source::frame(window.clone(), [4., 17., 4., 4.]))
        .id();
    let panel = app
        .world_mut()
        .spawn(source::frame(window.clone(), [2.; 4]))
        .id();
    app.update();
    app.update();
    let shown = |entity| -> Result<_, &'static str> {
        let world = app.world();
        Ok((
            world
                .get::<ImageNode>(entity)
                .ok_or("no picture")?
                .image
                .clone(),
            world.get::<source::Frame>(entity).ok_or("no frame")?.insets,
        ))
    };
    assert_eq!(shown(titled)?, (window.clone(), [4., 17., 4., 4.]));
    let (plain, insets) = shown(panel)?;
    assert_eq!(insets, [4.; 4]);
    assert_eq!(size(&app, &plain), Some(UVec2::new(104, 104)));
    assert_eq!(
        app.world().get::<Original>(panel).map(|old| &old.0),
        Some(&window)
    );
    Ok(())
}

fn parts(app: &mut App) -> [Entity; 5] {
    let world = app.world_mut();
    let area = world.spawn(Node::default()).id();
    let track = world
        .spawn((
            Scrollbar::new(area, ControlOrientation::Vertical, 12.),
            Node::default(),
        ))
        .id();
    let thumb = world
        .spawn((ScrollbarThumb::default(), ChildOf(track)))
        .id();
    let slider = world
        .spawn((
            Slider::default(),
            source::frame(Handle::default(), [1.; 4]),
            Node {
                height: px(16.),
                ..default()
            },
        ))
        .id();
    let arrow = world.spawn((Node::default(), Dress::DropDown)).id();
    let fill = world
        .spawn((
            Node::default(),
            Dress::Progress,
            BackgroundColor(Color::srgb_u8(0, 120, 0)),
        ))
        .id();
    [track, thumb, slider, arrow, fill]
}

#[test]
fn bars_sliders_and_arrows_are_dressed_once_and_follow_their_button() -> TestResult {
    let folder = tempfile::tempdir()?;
    let arrow_art = |state| Art::new(state, 20, 20);
    let (idle, down) = (
        arrow_art("images/skin/classic/button-dropdown-20x20-idle.png"),
        arrow_art("images/skin/classic/button-dropdown-20x20-pressed.png"),
    );
    let green = Art::new("images/progressbar-green-large.png", 1, 18);
    for art in [TRACK, THUMB, SLIDER, SLIDER_THUMB, idle, down, green] {
        write(folder.path(), art)?;
    }
    let mut app = app(folder.path());
    let [track, thumb, slider, arrow, fill] = parts(&mut app);
    app.update();
    let world = app.world();
    assert!(world.get::<source::Frame>(track).is_some());
    assert_eq!(
        world
            .get::<BackgroundGradient>(thumb)
            .map(|shade| shade.0.len()),
        Some(1)
    );
    assert_eq!(world.get::<Node>(slider).map(|n| n.height), Some(px(12.)));
    let image = |world: &World, entity| world.get::<ImageNode>(entity).map(|n| n.image.clone());
    let local = world.resource::<LocalArt>();
    assert_eq!(image(world, fill).as_ref(), local.known(green));
    let button = world
        .get::<Children>(arrow)
        .and_then(|children| children.first().copied())
        .ok_or("no arrow")?;
    assert_eq!(image(world, button).as_ref(), local.known(idle));
    app.world_mut().entity_mut(arrow).insert(Checked);
    app.update();
    let world = app.world();
    let local = world.resource::<LocalArt>();
    assert_eq!(image(world, button).as_ref(), local.known(down));
    assert_eq!(world.get::<Children>(arrow).map(|c| c.len()), Some(1));
    Ok(())
}

#[test]
fn without_pictures_nothing_is_dressed() -> TestResult {
    let folder = tempfile::tempdir()?;
    let mut app = app(folder.path());
    let [track, thumb, slider, arrow, fill] = parts(&mut app);
    app.update();
    let world = app.world();
    assert!(world.get::<source::Frame>(track).is_none());
    assert!(world.get::<BackgroundGradient>(thumb).is_none());
    assert_eq!(world.get::<Node>(slider).map(|n| n.height), Some(px(16.)));
    assert!(world.get::<Children>(arrow).is_none());
    assert!(world.get::<ImageNode>(fill).is_none());
    Ok(())
}

#[test]
fn a_bar_colour_finds_its_nearest_picture() {
    for (color, name) in [
        (Color::srgb_u8(0, 90, 0), "green"),
        (Color::srgb_u8(200, 30, 20), "red"),
        (Color::srgb_u8(40, 70, 190), "blue"),
        (Color::srgb_u8(90, 90, 92), "grey"),
        (Color::srgb_u8(200, 180, 20), "yellow"),
    ] {
        for low in [false, true] {
            assert!(progress_fill(color, low).file.contains(name), "{name}");
        }
        assert!(progress_fill(color, false).height > progress_fill(color, true).height);
    }
    assert!(
        points_fill(Color::srgb_u8(180, 20, 10))
            .file
            .contains("red")
    );
}

const BACK: Art = Art::new("images/back.png", 40, 10);
const FULL: Art = Art::new("images/full.png", 40, 10);

/// A groove, a pictured part, a bar filled by a quarter and a low progress bar.
fn dressed(app: &mut App) -> [Entity; 4] {
    let world = app.world_mut();
    let groove = world.spawn((Node::default(), Dress::Groove)).id();
    let back = world
        .spawn((
            Node::default(),
            BackgroundGradient::default(),
            Dress::Back(BACK),
        ))
        .id();
    let full = world
        .spawn((
            Node {
                width: percent(25.),
                ..default()
            },
            Dress::Filled(FULL),
        ))
        .id();
    let track = world
        .spawn(Node {
            height: px(5.),
            ..default()
        })
        .id();
    let low = world
        .spawn((
            Node::default(),
            Dress::Progress,
            BackgroundColor(Color::srgb_u8(200, 0, 0)),
            ChildOf(track),
        ))
        .id();
    [groove, back, full, low]
}

#[test]
fn an_item_square_shows_the_stone_of_the_original_or_a_dark_ground() -> TestResult {
    for present in [true, false] {
        let folder = tempfile::tempdir()?;
        if present {
            write(folder.path(), SLOT)?;
        }
        let mut app = app(folder.path());
        let inset = base_of(&mut app)?.inset;
        let slot = app
            .world_mut()
            .spawn((Node::default(), slot_frame(&inset)))
            .id();
        app.update();
        let world = app.world();
        let image = &world.get::<ImageNode>(slot).ok_or("no frame")?.image;
        let expected = if present {
            UVec2::new(34, 44)
        } else {
            UVec2::ZERO
        };
        assert_eq!(size(&app, image).unwrap_or_default(), expected);
        assert_eq!(world.get::<source::FrameFill>(slot).is_some(), !present);
    }
    Ok(())
}

#[test]
fn grooves_and_bars_show_the_present_pictures() -> TestResult {
    let folder = tempfile::tempdir()?;
    let red = Art::new("images/progressbar-red-small.png", 1, 12);
    let green = Art::new("images/progressbar-green-small.png", 1, 12);
    for art in [DARK_LINE, BRIGHT_LINE, BACK, FULL, red, green] {
        write(folder.path(), art)?;
    }
    let mut app = app(folder.path());
    let [groove, back, full, low] = dressed(&mut app);
    app.update();
    let world = app.world();
    let image = |world: &World, entity| world.get::<ImageNode>(entity).map(|n| n.image.clone());
    let line = image(world, groove).ok_or("no groove")?;
    assert_eq!(size(&app, &line), Some(UVec2::new(96, 2)));
    let local = world.resource::<LocalArt>();
    assert_eq!(image(world, back).as_ref(), local.known(BACK));
    assert!(world.get::<BackgroundGradient>(back).is_none());
    assert_eq!(image(world, full).as_ref(), local.known(FULL));
    assert_eq!(
        world.get::<ImageNode>(full).and_then(|image| image.rect),
        Some(Rect::new(0., 0., 10., 10.))
    );
    assert_eq!(image(world, low).as_ref(), local.known(red));
    app.world_mut()
        .entity_mut(low)
        .insert(BackgroundColor(Color::srgb_u8(0, 200, 0)));
    app.update();
    let world = app.world();
    let local = world.resource::<LocalArt>();
    assert_eq!(image(world, low).as_ref(), local.known(green));
    Ok(())
}

#[test]
fn without_pictures_grooves_and_bars_keep_their_colours() -> TestResult {
    let folder = tempfile::tempdir()?;
    let mut app = app(folder.path());
    let dressed = dressed(&mut app);
    app.update();
    let world = app.world();
    for entity in dressed {
        assert!(world.get::<ImageNode>(entity).is_none());
    }
    assert!(world.get::<BackgroundGradient>(dressed[1]).is_some());
    Ok(())
}

#[test]
fn a_chat_tab_shows_the_passive_and_the_active_picture() -> TestResult {
    for present in [true, false] {
        let folder = tempfile::tempdir()?;
        if present {
            for art in TABS {
                write(folder.path(), art)?;
            }
        }
        let mut app = app(folder.path());
        let tab = app
            .world_mut()
            .spawn((
                source::ButtonImages {
                    up: default(),
                    down: default(),
                },
                ButtonColor::Tab,
            ))
            .id();
        app.update();
        let images = app
            .world()
            .get::<source::ButtonImages>(tab)
            .ok_or("no button")?;
        let local = app.world().resource::<LocalArt>();
        let known = TABS.map(|art| local.known(art).cloned().unwrap_or_default());
        assert_eq!([images.up.clone(), images.down.clone()], known);
        assert_eq!(local.known(TABS[1]).is_some(), present);
    }
    Ok(())
}

#[test]
fn a_log_lies_on_the_repeated_stone_only_when_the_player_has_it() -> TestResult {
    for present in [true, false] {
        let folder = tempfile::tempdir()?;
        if present {
            write(folder.path(), STONE)?;
        }
        let mut app = app(folder.path());
        let log = app.world_mut().spawn((Node::default(), Dress::Stone)).id();
        app.update();
        let image = app.world().get::<ImageNode>(log);
        assert_eq!(image.is_some(), present);
        assert!(image.is_none_or(|image| matches!(
            image.image_mode,
            bevy::ui::widget::NodeImageMode::Tiled {
                tile_x: true,
                tile_y: true,
                stretch_value: 1.,
            }
        )));
    }
    Ok(())
}
