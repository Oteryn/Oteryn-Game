//! The window of the game map. The player resizes it by its edges and, once it is smaller than
//! the room for it, moves it inside that room. The map keeps its shape and fills the window.
//!
//! The room that the window leaves free is the border of the world region, so all that lies over
//! the map goes with it and the docks around it stay as they are.
use super::{
    GameRegions,
    layout::LayoutStore,
    modal::ModalGuard,
    viewport::{ViewMode, WorldViewport},
};
use crate::bevy_shell::{
    owner::HostOwner,
    ui::window_layout::{LayoutReset, ResizeCursor, resize},
};
use bevy::{
    picking::{
        events::{PointerCancel, PointerDrag, PointerDragEnd, PointerDragStart},
        hover::Hovered,
        pointer::{PointerButton, PointerId},
    },
    prelude::*,
    window::SystemCursorIcon,
};

/// The entry of the layout file, in interface pixels from the corner of the room.
const ENTRY: &str = "map";
/// The map stays readable and its handles stay apart.
const MIN_WIDTH: f32 = 240.;

/// Where the player put the map; without a place it has the whole room.
#[derive(Resource, Default)]
pub struct MapWindow {
    place: Option<Rect>,
    drag: Option<Drag>,
}

#[derive(Clone, Copy)]
struct Drag {
    pointer: PointerId,
    from: Rect,
}

/// Lies over the map as it is drawn and holds the handles.
#[derive(Component)]
struct Frame;

/// Resizes towards its side, or moves the map without one.
#[derive(Component, Clone, Copy)]
struct Handle(Option<IVec2>);

pub fn install(app: &mut App) {
    app.init_resource::<LayoutStore>()
        .init_resource::<MapWindow>()
        .add_observer(reset)
        .add_observer(cancel)
        .add_systems(Startup, setup.after(super::setup))
        .add_systems(Update, (apply, follow).chain());
}

fn setup(
    mut commands: Commands,
    regions: Option<Res<GameRegions>>,
    store: Res<LayoutStore>,
    mut window: ResMut<MapWindow>,
) {
    let Some(regions) = regions else {
        return;
    };
    window.place = store.layout.bounds(ENTRY).map(|[x, y, width, height]| {
        let corner = IVec2::new(x, y).as_vec2();
        Rect::from_corners(corner, corner + IVec2::new(width, height).as_vec2())
    });
    commands
        .entity(regions.world)
        .try_insert(BorderColor::all(Color::srgb_u8(70, 70, 70)));
    let frame = commands
        .spawn((
            Frame,
            Name::new("map.window"),
            Node {
                display: Display::None,
                position_type: PositionType::Absolute,
                ..default()
            },
            Pickable::IGNORE,
            ChildOf(regions.world),
        ))
        .id();
    let handle = |commands: &mut Commands, name: String, side, cursor, node: Node| {
        commands
            .spawn((
                Handle(side),
                ResizeCursor(cursor),
                Hovered::default(),
                Name::new(name),
                node,
                ChildOf(frame),
            ))
            .observe(start)
            .observe(drag)
            .observe(end)
            .id()
    };
    for (name, side, cursor) in resize::SIDES {
        let name = format!("map.resize.{name}");
        handle(
            &mut commands,
            name,
            Some(side),
            cursor,
            resize::handle(side),
        );
    }
    let grip = handle(
        &mut commands,
        "map.move".into(),
        None,
        SystemCursorIcon::Move,
        Node {
            display: Display::None,
            position_type: PositionType::Absolute,
            left: percent(50.),
            top: px(resize::EDGE),
            width: px(48.),
            height: px(8.),
            margin: UiRect::left(px(-24.)),
            border: UiRect::all(px(1.)),
            ..default()
        },
    );
    commands.entity(grip).try_insert((
        BackgroundColor(Color::srgb_u8(82, 82, 82)),
        BorderColor::all(Color::srgb_u8(150, 150, 150)),
    ));
}

/// Interface pixels of the whole room for the map.
fn room(region: &ComputedNode) -> Vec2 {
    region.size() * region.inverse_scale_factor()
}

/// The place of the map as it is drawn, from the corner of its window.
fn drawn(owner: &HostOwner, viewport: WorldViewport, region: &ComputedNode) -> Option<Rect> {
    let play = owner.play.as_ref()?;
    if !matches!(owner.view_mode, ViewMode::Panel) || viewport.size.min_element() == 0 {
        return None;
    }
    let scene = UVec2::from(play.view.scene().view().viewport_px());
    let corner = viewport.scene_offset(scene);
    let scale = region.inverse_scale_factor();
    Some(Rect::from_corners(
        corner * scale,
        (corner + scene.as_vec2()) * scale,
    ))
}

/// `place` moved and, if it must be, cut to lie in the room.
fn inside(place: Rect, room: Vec2) -> Rect {
    let size = place.size().min(room);
    let corner = place.min.max(Vec2::ZERO).min(room - size);
    Rect::from_corners(corner, corner + size)
}

/// The place after a drag of the edge or corner at `side`: `shape` is the width of the map for
/// its height, the opposite edge stays and the other axis grows from its middle.
fn reshaped(from: Rect, side: IVec2, distance: Vec2, room: Vec2, shape: f32) -> Rect {
    let free = |side: i32, min: f32, max: f32, room: f32| match side {
        -1 => max,
        1 => room - min,
        _ => room,
    };
    let most = free(side.x, from.min.x, from.max.x, room.x)
        .min(free(side.y, from.min.y, from.max.y, room.y) * shape);
    let asked = from.size() + side.as_vec2() * distance;
    let width = match (side.x, side.y) {
        (_, 0) => asked.x,
        (0, _) => asked.y * shape,
        _ => asked.x.max(asked.y * shape),
    };
    let width = width.max(MIN_WIDTH).min(most);
    let size = Vec2::new(width, width / shape);
    let corner = |side: i32, min: f32, max: f32, size: f32| match side {
        -1 => max - size,
        1 => min,
        _ => (min + max - size) / 2.,
    };
    let corner = Vec2::new(
        corner(side.x, from.min.x, from.max.x, size.x),
        corner(side.y, from.min.y, from.max.y, size.y),
    );
    inside(Rect::from_corners(corner, corner + size), room)
}

/// Gives the region the border that leaves the window its place.
fn apply(
    window: Res<MapWindow>,
    owner: NonSend<HostOwner>,
    regions: Option<Res<GameRegions>>,
    mut nodes: Query<(&mut Node, &ComputedNode)>,
) {
    let Some(regions) = regions else {
        return;
    };
    let Ok((mut node, computed)) = nodes.get_mut(regions.world) else {
        return;
    };
    let room = room(computed);
    if room.min_element() <= 0. {
        return;
    }
    let border = window
        .place
        .filter(|_| matches!(owner.view_mode, ViewMode::Panel))
        .map_or_else(UiRect::default, |place| {
            let place = inside(place, room);
            UiRect {
                left: px(place.min.x),
                right: px(room.x - place.max.x),
                top: px(place.min.y),
                bottom: px(room.y - place.max.y),
            }
        });
    if node.border != border {
        node.border = border;
    }
}

/// Keeps the handles at the edges of the drawn map.
fn follow(
    window: Res<MapWindow>,
    owner: NonSend<HostOwner>,
    viewport: Res<WorldViewport>,
    regions: Option<Res<GameRegions>>,
    computed: Query<&ComputedNode>,
    mut frames: Query<&mut Node, With<Frame>>,
    mut handles: Query<(&Handle, &mut Node), Without<Frame>>,
) {
    let Some(region) = regions.and_then(|regions| computed.get(regions.world).ok()) else {
        return;
    };
    let place = drawn(&owner, *viewport, region);
    for mut node in &mut frames {
        let mut next = node.clone();
        next.display = if place.is_some() {
            Display::Flex
        } else {
            Display::None
        };
        if let Some(place) = place {
            next.left = px(place.min.x);
            next.top = px(place.min.y);
            next.width = px(place.width());
            next.height = px(place.height());
        }
        node.set_if_neq(next);
    }
    // A map that has the whole room to itself has nowhere to go.
    let moves = window.place.is_some() || !owner.settings.preferences.graphics.fit_viewport;
    let display = if moves { Display::Flex } else { Display::None };
    for (handle, mut node) in &mut handles {
        if handle.0.is_none() && node.display != display {
            node.display = display;
        }
    }
}

fn start(
    mut event: On<PointerDragStart>,
    owner: NonSend<HostOwner>,
    viewport: Res<WorldViewport>,
    regions: Res<GameRegions>,
    computed: Query<&ComputedNode>,
    guard: ModalGuard,
    mut window: ResMut<MapWindow>,
) {
    event.propagate(false);
    if event.button != PointerButton::Primary
        || window.drag.is_some()
        || owner.modal_active()
        || !guard.allows(event.entity)
    {
        return;
    }
    let Ok(region) = computed.get(regions.world) else {
        return;
    };
    let from = match window.place {
        Some(place) => Some(inside(place, room(region))),
        None => drawn(&owner, *viewport, region),
    };
    window.drag = from.map(|from| Drag {
        pointer: event.pointer.id,
        from,
    });
}

#[allow(clippy::too_many_arguments)]
fn drag(
    mut event: On<PointerDrag>,
    handles: Query<&Handle>,
    regions: Res<GameRegions>,
    computed: Query<&ComputedNode>,
    scale: Option<Res<UiScale>>,
    guard: ModalGuard,
    mut owner: NonSendMut<HostOwner>,
    mut store: ResMut<LayoutStore>,
    mut window: ResMut<MapWindow>,
) {
    event.propagate(false);
    let Some(drag) = window
        .drag
        .filter(|drag| drag.pointer == event.pointer.id && event.button == PointerButton::Primary)
    else {
        return;
    };
    if owner.modal_active() || !guard.allows(event.entity) {
        finish(&mut window, &mut store);
        return;
    }
    let distance = event.distance / scale.map_or(1., |scale| scale.0);
    let (Ok(handle), Ok(region), Some(play)) = (
        handles.get(event.entity),
        computed.get(regions.world),
        &owner.play,
    ) else {
        return;
    };
    if !distance.is_finite() {
        return;
    }
    let room = room(region);
    let (width, height) = play.view.scene().view().viewport_px();
    let place = match handle.0 {
        Some(side) => reshaped(
            drag.from,
            side,
            distance,
            room,
            width as f32 / height as f32,
        ),
        None => inside(
            Rect::from_corners(drag.from.min + distance, drag.from.max + distance),
            room,
        ),
    };
    window.place = Some(place);
    // The map follows the size that the player gives its window.
    if !owner.settings.preferences.graphics.fit_viewport {
        let mut preferences = owner.settings.preferences.clone();
        preferences.graphics.fit_viewport = true;
        owner.settings.apply(preferences);
    }
}

fn end(
    mut event: On<PointerDragEnd>,
    mut store: ResMut<LayoutStore>,
    mut window: ResMut<MapWindow>,
) {
    event.propagate(false);
    if event.button == PointerButton::Primary
        && window
            .drag
            .is_some_and(|drag| drag.pointer == event.pointer.id)
    {
        finish(&mut window, &mut store);
    }
}

fn cancel(event: On<PointerCancel>, mut store: ResMut<LayoutStore>, mut window: ResMut<MapWindow>) {
    if window
        .drag
        .is_some_and(|drag| drag.pointer == event.pointer.id)
    {
        finish(&mut window, &mut store);
    }
}

/// Ends the drag and remembers where the map is now.
fn finish(window: &mut MapWindow, store: &mut LayoutStore) {
    window.drag = None;
    if let Some(place) = window.place {
        let corner = place.min.round().as_ivec2();
        let size = place.size().round().as_ivec2();
        store.remember_bounds(ENTRY, [corner.x, corner.y, size.x, size.y]);
    }
}

fn reset(_: On<LayoutReset>, mut store: ResMut<LayoutStore>, mut window: ResMut<MapWindow>) {
    *window = MapWindow::default();
    store.forget(ENTRY);
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROOM: Vec2 = Vec2::new(1000., 600.);

    fn place(x: f32, y: f32, width: f32, height: f32) -> Rect {
        Rect::from_corners(Vec2::new(x, y), Vec2::new(x + width, y + height))
    }

    #[test]
    fn an_edge_keeps_the_opposite_one_and_the_shape_of_the_map() {
        let from = place(200., 100., 600., 400.);
        let drag = |side, x, y| reshaped(from, side, Vec2::new(x, y), ROOM, 1.5);
        let east = drag(IVec2::new(1, 0), -150., 40.);
        assert_eq!(east, place(200., 150., 450., 300.));
        let north = drag(IVec2::new(0, -1), 40., 100.);
        assert_eq!(north, place(275., 200., 450., 300.));
        let corner = drag(IVec2::new(-1, -1), 150., 300.);
        assert_eq!(corner, place(350., 200., 450., 300.));
        // No further than the room, and no smaller than can be read.
        assert_eq!(
            drag(IVec2::new(1, 1), 900., 900.),
            place(200., 100., 750., 500.)
        );
        assert_eq!(drag(IVec2::new(1, 0), -900., 0.).width(), MIN_WIDTH);
    }

    #[test]
    fn a_smaller_room_cuts_the_place_and_keeps_it_inside() {
        let from = place(200., 100., 600., 400.);
        assert_eq!(inside(from, ROOM), from);
        assert_eq!(
            inside(from, Vec2::new(700., 450.)),
            place(100., 50., 600., 400.)
        );
        assert_eq!(
            inside(from, Vec2::new(500., 300.)),
            place(0., 0., 500., 300.)
        );
    }
}
