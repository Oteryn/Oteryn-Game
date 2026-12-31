
use super::*;
use crate::bevy_shell::local_art::tests::{TestResult, write};

const STRIP: LocalPicture = LocalPicture {
    cell: Some([32, 0, 32, 32]),
    ..LocalPicture::whole("images/strip.png", 96, 32)
};
const ICON: LocalPicture = LocalPicture::whole("images/icon.png", 12, 12);
const ABSENT: LocalPicture = LocalPicture::whole("images/absent.png", 12, 12);
const OUTSIDE: LocalPicture = LocalPicture {
    cell: Some([90, 0, 32, 32]),
    ..STRIP
};

/// The drawn cell and its size, and whether the built-in picture shows.
fn drawn(world: &World, entity: Entity) -> (Option<(Option<Rect>, Val)>, bool) {
    let shows = |entity| {
        world
            .get::<Node>(entity)
            .is_some_and(|node| node.display != Display::None)
    };
    let local = world.get::<Children>(entity).and_then(|children| {
        children.iter().find_map(|child| {
            let image = world.get::<ImageNode>(child)?;
            Some((image.rect, world.get::<Node>(child)?.width))
        })
    });
    let built_in = world
        .get::<Wanted>(entity)
        .is_some_and(|wanted| shows(wanted.built_in) && shows(entity));
    (local, built_in)
}

#[test]
fn a_local_picture_covers_the_built_in_one_only_when_present() -> TestResult {
    let folder = tempfile::tempdir()?;
    write(folder.path(), STRIP.art)?;
    write(folder.path(), ICON.art)?;
    let mut app = App::new();
    app.insert_resource(LocalArt::at(folder.path()))
        .insert_resource(Assets::<Image>::default())
        .add_systems(PostUpdate, resolve);
    let parent = app.world_mut().spawn(Node::default()).id();
    let skins = Skins {
        buttons: source::ButtonImages {
            up: default(),
            down: default(),
        },
        checked: default(),
        unchecked: default(),
        frame: default(),
        inset: default(),
        font: default(),
    };
    let mut commands = app.world_mut().commands();
    let mut show = |wanted, built_in: Picture, size| {
        picture(
            &mut commands,
            &skins,
            parent,
            &Picture::Local(wanted, Box::new(built_in)),
            size,
        )
    };
    let strip = show(STRIP, Picture::Unknown, 16.);
    let icon = show(ICON, Picture::None, 32.);
    let absent = show(ABSENT, Picture::Unknown, 32.);
    let nothing = show(ABSENT, Picture::None, 32.);
    let outside = show(OUTSIDE, Picture::Unknown, 32.);
    app.world_mut().flush();
    app.update();
    let world = app.world();
    let cell = Rect::new(32., 0., 64., 32.);
    assert_eq!(drawn(world, strip), (Some((Some(cell), px(16.))), false));
    // A small picture is not stretched.
    let whole = Rect::new(0., 0., 12., 12.);
    assert_eq!(drawn(world, icon), (Some((Some(whole), px(12.))), false));
    assert_eq!(drawn(world, absent), (None, true));
    assert_eq!(drawn(world, nothing), (None, false));
    assert_eq!(drawn(world, outside), (None, true));
    Ok(())
}
