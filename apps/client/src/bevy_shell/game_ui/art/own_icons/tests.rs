use super::super::{ArtFallback, install, local_icons::clip, spawn};
use super::own_symbols::GREY;
use super::*;
use crate::bevy_shell::local_art::tests::{TestResult, write};
use bevy::ui::Pressed;

fn arts() -> Vec<Art> {
    let mut arts: Vec<Art> = WHOLE.iter().map(|(_, art)| *art).collect();
    for (pairs, w, h) in [
        (BUTTONS, 20, 20),
        (SMALL_BUTTONS, 12, 12),
        (PURSE, 34, 12),
        (SIDEBAR, 9, 27),
        (BOOST, 76, 14),
    ] {
        for (_, files) in pairs {
            arts.extend(files.map(|file| Art::new(file, w, h)));
        }
    }
    for (.., parts) in SHEETS {
        arts.extend(parts.iter().map(|(art, ..)| *art));
    }
    arts.extend(SYMBOLS.iter().map(|(_, art)| *art));
    arts.extend(CENTRED.iter().map(|(.., art)| *art));
    arts.extend(ARROWS.iter().flat_map(|(_, arts, _)| *arts));
    arts.extend([GREY[0], GREY[1], SKULL_STRIP, SHIELD_STRIP]);
    arts.extend([SKILL_STRIP, GROUP_STRIP]);
    arts.extend([TIME, FLOORS]);
    arts
}

#[test]
fn a_full_folder_fills_every_icon_and_strip() -> TestResult {
    let folder = tempfile::tempdir()?;
    for art in arts() {
        write(folder.path(), art)?;
    }
    let mut images = Assets::<Image>::default();
    let (mut icons, mut strips) = (Icons::default(), MapStrips::default());
    fill(
        &mut LocalArt::at(folder.path()),
        &mut images,
        &mut icons,
        &mut strips,
    );
    for pairs in [BUTTONS, SMALL_BUTTONS, PURSE, SIDEBAR, BOOST] {
        for (key, _) in pairs {
            let (handle, mode) = icons.get(key).ok_or(*key)?;
            let size = images.get(handle).ok_or(*key)?.size().as_vec2();
            // Both states together are the whole sheet.
            let both = [false, true].map(|down| clip(*mode, down));
            assert_eq!(both[0].map(|r| r.min), Some(Vec2::ZERO), "{key}");
            assert_eq!(both[1].map(|r| r.max), Some(size), "{key}");
        }
    }
    for (key, _) in WHOLE.iter().chain(SYMBOLS) {
        assert!(icons.get(key).is_some(), "{key}");
    }
    for (key, ..) in ARROWS {
        let (handle, _) = icons.get(key).ok_or(key)?;
        let size = images.get(handle).map(Image::size);
        assert_eq!(size, Some(UVec2::new(17, 51)), "{key}");
    }
    for (key, [w, h], _) in CENTRED {
        let (handle, mode) = icons.get(key).ok_or(*key)?;
        let size = images.get(handle).map(Image::size);
        assert_eq!((size, *mode), (Some(UVec2::new(*w, *h)), 0), "{key}");
    }
    // The button in the chat row is as small as its neighbours, not a button of the toolbar.
    assert!(CENTRED.iter().any(|(key, ..)| *key == "chat-exiva"));
    for (key, _) in SKILLS.iter().chain(GROUPS) {
        assert!(icons.get(key).is_some(), "{key}");
    }
    for skill in oteryn_client_ui::skill_progress::SKILL_LABELS {
        assert!(SKILLS.iter().any(|(key, _)| *key == skill), "{skill}");
    }
    // No drawing of our own is left on the toolbar or among the fixed slots.
    use crate::bevy_shell::ui::toolbar::grid;
    for (label, ..) in grid::entries() {
        let key = grid::key(label);
        assert!(icons.get(&key).is_some(), "{key}");
    }
    for (key, _) in super::super::SLOTS {
        // The centre button gives way to the floor picture of the same folder.
        assert!(
            *key == "minimap-centre" || icons.get(key).is_some(),
            "{key}"
        );
    }
    for (shield, count) in [(false, 6), (true, 11)] {
        assert!(mark(Some(&icons), shield, 0).is_none());
        assert!(mark(Some(&icons), shield, count).is_some());
        assert!(mark(Some(&icons), shield, count + 1).is_none());
    }
    // The third skull is the third cell; red is the picture's own x.
    let red = |shield, value| {
        let image = images.get(&mark(Some(&icons), shield, value)?)?;
        image.data.as_ref()?.first().copied()
    };
    assert_eq!(red(false, 3), Some(22));
    assert_eq!(red(true, 11), Some(110));
    for (key, size, _) in SHEETS {
        let (handle, _) = icons.get(key).ok_or(*key)?;
        assert_eq!(
            images.get(handle).map(Image::size),
            Some(UVec2::from(*size)),
            "{key}"
        );
    }
    assert!(strips.time.is_some() && strips.floors.is_some());
    Ok(())
}

/// The picture's cell and the caption's display of a slot.
fn shown(app: &App, slot: Entity) -> (Option<Rect>, Option<Display>) {
    let world = app.world();
    let caption = world.get::<Children>(slot).and_then(|children| {
        children
            .iter()
            .find(|child| world.get::<ArtFallback>(*child).is_some())
    });
    (
        world.get::<ImageNode>(slot).and_then(|image| image.rect),
        caption
            .and_then(|caption| world.get::<Node>(caption))
            .map(|node| node.display),
    )
}

#[test]
fn slots_show_present_pictures_with_their_state_and_else_their_text() -> TestResult {
    let folder = tempfile::tempdir()?;
    let title = Art::new("images/skin/classic/icon-vip-widget.png", 12, 12);
    write(folder.path(), title)?;
    for file in [
        "images/button-skills-up.png",
        "images/button-skills-down.png",
    ] {
        write(folder.path(), Art::new(file, 20, 20))?;
    }
    // One state alone is no button.
    write(
        folder.path(),
        Art::new("images/button-options-up.png", 20, 20),
    )?;
    for (key, _, parts) in SHEETS {
        if *key == STATES {
            for (art, ..) in *parts {
                write(folder.path(), *art)?;
            }
        }
    }
    let mut app = App::new();
    app.insert_resource(Assets::<Image>::default())
        .insert_resource(LocalArt::at(folder.path()));
    install(&mut app);
    let mut commands = app.world_mut().commands();
    let mut slot = |key: &str| spawn(&mut commands, &default(), key, "T", Vec2::splat(20.));
    let skills = slot("control-skills");
    let options = slot("control-options");
    let state = slot("player-state-flags-31");
    let vip = slot("control-vip");
    let badge = spawn(
        &mut commands,
        &default(),
        "control-vip",
        "T",
        Vec2::splat(12.),
    );
    app.world_mut().flush();
    app.update();
    let up = Rect::new(0., 0., 20., 20.);
    assert_eq!(shown(&app, skills), (Some(up), Some(Display::None)));
    assert_eq!(shown(&app, options), (None, Some(Display::Flex)));
    // The title of a widget has a symbol of its own; its button keeps the present look.
    let picture = app.world().get::<ImageNode>(badge).map(|n| n.image.clone());
    assert_eq!(
        picture.as_ref(),
        app.world().resource::<LocalArt>().known(title)
    );
    assert_eq!(shown(&app, vip), (None, Some(Display::Flex)));
    let cell = Rect::new(279., 0., 288., 9.);
    assert_eq!(shown(&app, state), (Some(cell), Some(Display::None)));
    app.world_mut().entity_mut(skills).insert(Pressed);
    app.update();
    let down = Rect::new(20., 0., 40., 20.);
    assert_eq!(shown(&app, skills).0, Some(down));
    Ok(())
}

#[test]
fn the_boost_button_takes_the_size_of_its_picture_only_when_present() -> TestResult {
    for present in [true, false] {
        let folder = tempfile::tempdir()?;
        if present {
            for (_, files) in BOOST {
                for file in *files {
                    write(folder.path(), Art::new(file, 76, 14))?;
                }
            }
        }
        let mut app = App::new();
        app.insert_resource(Assets::<Image>::default())
            .insert_resource(LocalArt::at(folder.path()));
        install(&mut app);
        let size = Vec2::new(50., 13.);
        let mut commands = app.world_mut().commands();
        let boost = spawn(
            &mut commands,
            &default(),
            "status-xp-boost",
            "XP Boost",
            size,
        );
        app.world_mut().flush();
        app.world_mut().entity_mut(boost).insert(Pressed);
        app.update();
        let node = app.world().get::<Node>(boost).ok_or("no button")?;
        let (picture, caption, [width, height]) = if present {
            let down = Rect::new(76., 0., 152., 14.);
            (Some(down), Display::None, [76., 14.])
        } else {
            (None, Display::Flex, size.to_array())
        };
        assert_eq!([node.width, node.height], [px(width), px(height)]);
        assert_eq!(shown(&app, boost), (picture, Some(caption)));
    }
    Ok(())
}
