//! The picture of the chosen house (`house.otui`): the map around its entrance with buttons for the
//! floor and the zoom. Every entrance on the floor of the house has its dot there.
use super::*;
use crate::bevy_shell::game_ui::{
    art,
    cyclopedia_map::terrain::{Cache, Look, Sight},
};
use crate::bevy_shell::ui::sheet;
use bevy::ecs::system::SystemParam;

/// The zoom a house is shown with first, and its limits.
const ZOOM: i8 = 2;
const ZOOMS: (i8, i8) = (-1, 5);

/// The parts of the picture.
#[derive(Clone, Copy, Debug)]
pub struct Parts {
    /// The picture itself is a child of this frame.
    pub frame: Entity,
    pub ground: Entity,
    pub dots: Entity,
    pub turns: Entity,
}

/// What the picture shows. The Map tab has files of its own, so that closing it takes nothing
/// away here.
#[derive(Resource, Default)]
pub struct Picture {
    cache: Cache,
    /// The entrance of the chosen house.
    house: Option<(u16, u16, i8)>,
    pub floor: i8,
    pub zoom: i8,
}

/// A button of the picture.
#[derive(Clone, Copy, Component, Debug, PartialEq, Eq)]
pub enum Turn {
    Floor(i8),
    Zoom(i8),
}

/// A dot at the entrance of a house.
#[derive(Clone, Copy, Component, Debug)]
pub struct Entrance(pub (u16, u16, i8));

pub(super) fn build(commands: &mut Commands, skins: &Skins, frame: Entity) -> Parts {
    let ground = commands
        .spawn((
            sheet::named("cyclopedia.houses.ground"),
            ImageNode::default(),
            Pickable::IGNORE,
            ChildOf(frame),
        ))
        .id();
    let dots = commands
        .spawn((
            sheet::named("cyclopedia.houses.dots"),
            Pickable::IGNORE,
            ChildOf(frame),
        ))
        .id();
    let turns = commands
        .spawn((
            sheet::styled(
                "cyclopedia.houses.turns",
                Node {
                    display: Display::None,
                    ..default()
                },
            ),
            ChildOf(frame),
        ))
        .id();
    for (name, key, turn) in [
        ("floor.up", "minimap-floor-up", Turn::Floor(-1)),
        ("floor.down", "minimap-floor-down", Turn::Floor(1)),
        ("zoom.in", "minimap-zoom-in", Turn::Zoom(1)),
        ("zoom.out", "minimap-zoom-out", Turn::Zoom(-1)),
    ] {
        let button = art::fixed(commands, &skins.font, key, Vec2::splat(20.));
        commands
            .entity(button)
            .try_insert((
                Name::new(format!("cyclopedia.houses.{name}")),
                bevy::ui_widgets::Button,
                turn,
                ChildOf(turns),
            ))
            .observe(turned);
    }
    Parts {
        frame,
        ground,
        dots,
        turns,
    }
}

fn turned(
    event: On<Activate>,
    turns: Query<&Turn>,
    owner: NonSend<HostOwner>,
    state: Res<HouseWindow>,
    mut picture: ResMut<Picture>,
    guard: ModalGuard,
) {
    if !ready(&owner, &state, &guard, event.entity) {
        return;
    }
    match turns.get(event.entity) {
        Ok(Turn::Floor(step)) => picture.floor = (picture.floor + step).clamp(0, 15),
        Ok(Turn::Zoom(step)) => picture.zoom = (picture.zoom + step).clamp(ZOOMS.0, ZOOMS.1),
        Err(_) => {}
    }
}

#[derive(SystemParam)]
pub(super) struct Canvas<'w, 's> {
    map: Res<'w, Cache>,
    images: Option<ResMut<'w, Assets<Image>>>,
    sizes: Query<'w, 's, &'static ComputedNode>,
    grounds: Query<'w, 's, (&'static mut ImageNode, &'static mut Node), Without<Entrance>>,
    dots: Query<'w, 's, (&'static Entrance, &'static mut Node), Without<ImageNode>>,
    nodes: Query<'w, 's, &'static mut Node, (Without<ImageNode>, Without<Entrance>)>,
}
impl Picture {
    /// What is on the screen.
    #[cfg(any(test, feature = "test-support"))]
    pub fn painted(&self) -> Option<Sight> {
        self.cache.painted().map(|(look, ..)| look.sight)
    }
}
impl Canvas<'_, '_> {
    fn display(&mut self, entity: Entity, shown: bool) {
        let display = if shown { Display::Flex } else { Display::None };
        if let Ok(mut node) = self.nodes.get_mut(entity)
            && node.display != display
        {
            node.display = display;
        }
    }
    fn size(&self, frame: Entity) -> UVec2 {
        self.sizes.get(frame).map_or(UVec2::ZERO, |node| {
            let size = (node.size() * node.inverse_scale_factor()).round();
            size.as_uvec2().min(UVec2::splat(1024))
        })
    }
}

/// Draws the surroundings of the chosen house and keeps the entrances on their tiles.
pub(super) fn draw(
    owner: NonSend<HostOwner>,
    state: Res<HouseWindow>,
    mut picture: ResMut<Picture>,
    mut canvas: Canvas,
) {
    let (Some(view), Some(play)) = (state.view, &owner.play) else {
        if picture.cache.used() || picture.house.is_some() {
            picture.cache.close();
            picture.house = None;
        }
        return;
    };
    let parts = view.map;
    let chosen = state.map.iter().find(|house| house.selected);
    if let Some(house) = chosen
        && picture.house != Some(house.position)
    {
        picture.house = Some(house.position);
        picture.floor = house.position.2.clamp(0, 15);
        picture.zoom = ZOOM;
    }
    let house = picture.house.filter(|_| chosen.is_some());
    canvas.display(parts.turns, house.is_some());
    // Without a house the words stand there; the entrances are on its floor only.
    canvas.display(
        parts.dots,
        house.is_none_or(|house| house.2 == picture.floor),
    );
    let size = canvas.size(parts.frame);
    let Ok((mut image, mut ground)) = canvas.grounds.get_mut(parts.ground) else {
        return;
    };
    let shown = if house.is_some() {
        Display::Flex
    } else {
        Display::None
    };
    if ground.display != shown {
        ground.display = shown;
    }
    let Some((x, y, _)) = house.filter(|_| size.cmpgt(UVec2::ZERO).all()) else {
        return;
    };
    let sight = Sight {
        centre: (i32::from(x), i32::from(y)),
        floor: picture.floor,
        zoom: picture.zoom,
        size,
    };
    let picture = &mut *picture;
    picture.cache.share(&canvas.map);
    picture.cache.open();
    if let (Some(satellite), Some(images)) =
        (picture.cache.satellite(sight.floor), &mut canvas.images)
    {
        let look = Look {
            sight,
            surface: satellite,
            opacity: 100,
        };
        picture.cache.draw(look, &play.view, images);
    }
    picture.cache.place(sight, &mut image, &mut ground);
    for (entrance, mut node) in &mut canvas.dots {
        let (x, y, _) = entrance.0;
        let middle = sight.point(f64::from(x) + 0.5, f64::from(y) + 0.5).round();
        // The sheet gives a dot its size and the margin that puts its middle there.
        if [node.left, node.top] != [px(middle.x), px(middle.y)] {
            [node.left, node.top] = [px(middle.x), px(middle.y)];
        }
    }
}
