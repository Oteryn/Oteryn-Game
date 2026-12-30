//! A picture from the player's own folder over a built-in one.
use super::*;
use crate::bevy_shell::local_art::{Art, LocalArt};

/// A picture of `OTERYN_LOCAL_ART`, or one cell of a strip.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(in crate::bevy_shell::game_ui) struct LocalPicture {
    pub art: Art,
    /// `[x, y, width, height]` within the picture.
    pub cell: Option<[u32; 4]>,
}
impl LocalPicture {
    pub(in crate::bevy_shell::game_ui) const fn whole(
        file: &'static str,
        width: u32,
        height: u32,
    ) -> Self {
        Self {
            art: Art::new(file, width, height),
            cell: None,
        }
    }
}

/// A small picture of the folder before a text; it takes no room while the folder has none.
pub(in crate::bevy_shell::game_ui) fn icon(
    commands: &mut Commands,
    skins: &Skins,
    parent: Entity,
    wanted: LocalPicture,
    size: f32,
) -> Entity {
    let icon = Picture::Local(wanted, Box::default());
    let entity = picture(commands, skins, parent, &icon, size);
    commands
        .entity(entity)
        .entry::<Node>()
        .and_modify(|mut node| node.margin = UiRect::right(px(3.)));
    entity
}

/// A picture that is not square, in its own size; it takes no room while the folder has none.
pub(in crate::bevy_shell::game_ui) fn exact(
    commands: &mut Commands,
    skins: &Skins,
    parent: Entity,
    wanted: LocalPicture,
) -> Entity {
    let [width, height] = wanted
        .cell
        .map_or([wanted.art.width, wanted.art.height], |[_, _, w, h]| [w, h]);
    let longest = width.max(height) as f32;
    let picture = Picture::Local(wanted, Box::default());
    let entity = self::picture(commands, skins, parent, &picture, longest);
    commands
        .entity(entity)
        .entry::<Node>()
        .and_modify(move |mut node| {
            node.width = px(width as f32);
            node.height = px(height as f32);
        });
    entity
}

/// The 12x12 symbol at the left end of a window's caption, which stays in the middle.
pub(in crate::bevy_shell::game_ui) fn caption_icon(
    commands: &mut Commands,
    skins: &Skins,
    caption: Entity,
    file: &'static str,
) {
    let entity = icon(
        commands,
        skins,
        caption,
        LocalPicture::whole(file, 12, 12),
        12.,
    );
    commands
        .entity(entity)
        .entry::<Node>()
        .and_modify(|mut node| {
            node.position_type = PositionType::Absolute;
            node.left = px(-5.);
        });
}

/// Lets the picture of the folder be larger than the built-in one, over the space around it.
pub(in crate::bevy_shell::game_ui) fn local_size(
    commands: &mut Commands,
    entity: Entity,
    size: f32,
) {
    commands
        .entity(entity)
        .entry::<Wanted>()
        .and_modify(move |mut wanted| wanted.size = size);
}

/// A picture that takes the place of `built_in`, a node of the window's own, when it is there.
pub(in crate::bevy_shell::game_ui) fn over(
    commands: &mut Commands,
    parent: Entity,
    picture: LocalPicture,
    built_in: Entity,
    size: f32,
) -> Entity {
    let room = Node {
        width: px(size),
        height: px(size),
        justify_content: JustifyContent::Center,
        align_items: AlignItems::Center,
        ..default()
    };
    let wanted = Wanted {
        picture,
        built_in,
        size,
        grows: false,
        tint: Color::WHITE,
    };
    in_place(commands, parent, room, wanted)
}

/// Draws a picture of the folder in the place of `built_in`, a child of the same `parent`: as large
/// as `size` allows and in the colour `tint`. Without the picture everything stays as it is.
pub(in crate::bevy_shell::game_ui) fn local_over(
    commands: &mut Commands,
    parent: Entity,
    built_in: Entity,
    picture: LocalPicture,
    size: f32,
    tint: Color,
) -> Entity {
    let wanted = Wanted {
        picture,
        built_in,
        size,
        grows: true,
        tint,
    };
    in_place(commands, parent, Node::default(), wanted)
}

fn in_place(commands: &mut Commands, parent: Entity, room: Node, wanted: Wanted) -> Entity {
    let room = Node {
        display: Display::None,
        flex_shrink: 0.,
        ..room
    };
    commands
        .spawn((Pickable::IGNORE, room, wanted, ChildOf(parent)))
        .id()
}

/// Waits for the folder's answer; `built_in` is drawn until then and stays when it has nothing.
#[derive(Component)]
pub(super) struct Wanted {
    picture: LocalPicture,
    built_in: Entity,
    size: f32,
    /// Whether the picture may be drawn larger than it is.
    grows: bool,
    tint: Color,
}

pub(super) fn spawn(
    commands: &mut Commands,
    skins: &Skins,
    parent: Entity,
    wanted: LocalPicture,
    built_in: &Picture,
    size: f32,
) -> Entity {
    let entity = commands
        .spawn((
            Pickable::IGNORE,
            Node {
                width: px(size),
                height: px(size),
                flex_shrink: 0.,
                justify_content: JustifyContent::Center,
                align_items: AlignItems::Center,
                // Without a built-in picture an absent file takes no room.
                display: if *built_in == Picture::None {
                    Display::None
                } else {
                    Display::Flex
                },
                ..default()
            },
            ChildOf(parent),
        ))
        .id();
    let built_in = picture(commands, skins, entity, built_in, size);
    commands.entity(entity).try_insert(Wanted {
        picture: wanted,
        built_in,
        size,
        grows: false,
        tint: Color::WHITE,
    });
    entity
}

pub(super) fn resolve(
    mut commands: Commands,
    local: Option<ResMut<LocalArt>>,
    images: Option<ResMut<Assets<Image>>>,
    wanted: Query<(Entity, &Wanted), Added<Wanted>>,
    mut nodes: Query<&mut Node>,
) {
    let (Some(mut local), Some(mut images)) = (local, images) else {
        return;
    };
    for (entity, wanted) in &wanted {
        let art = wanted.picture.art;
        let [x, y, width, height] = wanted.picture.cell.unwrap_or([0, 0, art.width, art.height]);
        if width == 0 || height == 0 || x + width > art.width || y + height > art.height {
            continue;
        }
        let Some(image) = local.get(&mut images, art) else {
            continue;
        };
        for (node, display) in [(entity, Display::Flex), (wanted.built_in, Display::None)] {
            if let Ok(mut node) = nodes.get_mut(node) {
                node.display = display;
            }
        }
        // Drawn at its own size or smaller, unless the window asks for more.
        let fitting = wanted.size / width.max(height) as f32;
        let scale = if wanted.grows {
            fitting
        } else {
            fitting.min(1.)
        };
        let min = UVec2::new(x, y).as_vec2();
        let drawn = UVec2::new(width, height).as_vec2();
        commands.spawn((
            Pickable::IGNORE,
            ImageNode {
                rect: Some(Rect::from_corners(min, min + drawn)),
                color: wanted.tint,
                image_mode: bevy::ui::widget::NodeImageMode::Stretch,
                ..ImageNode::new(image)
            },
            Node {
                width: px(drawn.x * scale),
                height: px(drawn.y * scale),
                flex_shrink: 0.,
                ..default()
            },
            ChildOf(entity),
        ));
    }
}

/// What the tests of the windows ask about the drawn pictures.
#[cfg(test)]
pub(in crate::bevy_shell::game_ui) mod probe {
    use super::*;

    /// An app that draws the pictures of `root`.
    pub(in crate::bevy_shell::game_ui) fn install(app: &mut App, root: &std::path::Path) {
        app.insert_resource(LocalArt::at(root));
        super::super::pictures(app);
    }
    /// The shown cell of every node that draws `art`; `None` stands for the whole picture.
    pub(in crate::bevy_shell::game_ui) fn cells(app: &mut App, art: Art) -> Vec<Option<Rect>> {
        let Some(wanted) = app.world().resource::<LocalArt>().known(art).cloned() else {
            return Vec::new();
        };
        let world = app.world_mut();
        world
            .query::<&ImageNode>()
            .iter(world)
            .filter(|image| image.image == wanted)
            .map(|image| image.rect)
            .collect()
    }
    /// The rectangle of the cell `index` in a strip of square cells.
    pub(in crate::bevy_shell::game_ui) fn cell(index: u32, side: u32) -> Option<Rect> {
        let min = UVec2::new(index * side, 0).as_vec2();
        Some(Rect::from_corners(min, min + Vec2::splat(side as f32)))
    }
}

/// Draws the pictures in a test without the other parts.
#[cfg(test)]
pub(in crate::bevy_shell::game_ui) fn draw_pictures(app: &mut App) {
    app.add_systems(PostUpdate, resolve);
}

#[cfg(test)]
mod tests {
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
}
