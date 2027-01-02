//! A pile on the ground dragged with the raw mouse to another ground tile.
use super::{picking_tests::current_pointer, *};
use crate::bevy_shell::{
    game_ui::modal,
    input::RouteInput,
    input_route::{NativeInput, route},
};
use bevy::{
    input_focus::InputFocus,
    picking::{
        backend::HitData,
        events::{PointerDragDrop, PointerPress},
        hover::HoverMap,
        pointer::{PointerButton, PointerId},
    },
    window::PrimaryWindow,
    winit::RawWinitWindowEvent,
};
use oteryn_session::item_movement::{MoveRequest, WorldTilePosition};
use winit::{
    dpi::PhysicalPosition,
    event::{DeviceId, ElementState, WindowEvent},
    keyboard::ModifiersState,
    window::WindowId,
};

fn raw(app: &mut App, event: WindowEvent) {
    app.world_mut().write_message(RawWinitWindowEvent {
        window_id: WindowId::dummy(),
        event,
    });
}
fn no_hit() -> HitData {
    HitData::new(Entity::PLACEHOLDER, 0., None, None)
}
/// Publishes the picking pointer over the world, then the raw cursor move to the same pixel.
fn aim(app: &mut App, window: Entity, world: Entity, point: Vec2) {
    current_pointer(app, window, point, 1.);
    let mut hover = app.world_mut().resource_mut::<HoverMap>();
    let hits = hover.entry(PointerId::Mouse).or_default();
    hits.clear();
    hits.insert(world, no_hit());
    raw(
        app,
        WindowEvent::CursorMoved {
            device_id: DeviceId::dummy(),
            position: PhysicalPosition::new(f64::from(point.x), f64::from(point.y)),
        },
    );
}
fn left(app: &mut App, state: ElementState) {
    raw(
        app,
        WindowEvent::MouseInput {
            device_id: DeviceId::dummy(),
            state,
            button: winit::event::MouseButton::Left,
        },
    );
}

/// What a drag of the nine-item pile at 100,100 to the tile two steps east asks for.
struct Dropped {
    request: Option<MoveRequest>,
    asks_for_a_count: bool,
}

/// `counted`: the server moves parts of a stack. `held` is pressed when the button goes up.
fn drag_two_tiles_east(
    counted: bool,
    held: ModifiersState,
) -> Result<Dropped, Box<dyn std::error::Error>> {
    let (owner, ui, gesture, viewport, source, mut rx) = fixture(counted, false)?;
    let tile_px = owner
        .play
        .as_ref()
        .ok_or("play")?
        .view
        .scene()
        .view()
        .tile_px();
    let target = source + Vec2::new(2. * tile_px as f32, 0.);
    let mut app = App::new();
    app.add_plugins(MinimalPlugins)
        .add_message::<RawWinitWindowEvent>()
        .init_resource::<InputFocus>()
        .insert_non_send(owner)
        .insert_non_send(NativeInput::default())
        .insert_resource(ui)
        .insert_resource(gesture)
        .insert_resource(viewport)
        .add_systems(Update, route.in_set(RouteInput))
        .add_observer(picking::press);
    modal::install(&mut app);
    let window = app
        .world_mut()
        .spawn((Window::default(), PrimaryWindow))
        .id();
    let size = viewport.size.as_vec2();
    let world = app
        .world_mut()
        .spawn((
            WorldRegion,
            Node::default(),
            ComputedNode { size, ..default() },
            UiGlobalTransform::from_translation(viewport.origin.as_vec2() + size / 2.),
        ))
        .observe(picking::world_drop)
        .id();
    app.insert_resource(GameRegions {
        vitals: world,
        minimap: world,
        equipment: world,
        containers: world,
        battle: world,
        skills: world,
        vip: world,
        analyzers: world,
        chat: world,
        bars: world,
        world,
    });
    aim(&mut app, window, world, source);
    // The router drops the input of the frame that admits a session.
    app.update();

    aim(&mut app, window, world, source);
    app.world_mut().trigger(PointerPress {
        entity: world,
        pointer: picking_tests::pointer(window, source, 1.),
        button: PointerButton::Primary,
        hit: no_hit(),
        count: 1,
    });
    left(&mut app, ElementState::Pressed);
    app.update();
    aim(&mut app, window, world, target);
    app.update();
    if rx.try_recv().is_ok() {
        return Err("the press or the drag alone already sent a command".into());
    }

    raw(&mut app, WindowEvent::ModifiersChanged(held.into()));
    app.world_mut().trigger(PointerDragDrop {
        entity: world,
        dropped: world,
        pointer: picking_tests::pointer(window, target, 1.),
        button: PointerButton::Primary,
        hit: no_hit(),
    });
    left(&mut app, ElementState::Released);
    app.update();
    let play = app
        .world()
        .non_send::<HostOwner>()
        .play
        .as_ref()
        .ok_or("play")?;
    let request = match rx.try_recv() {
        Ok(command) => Some(
            play.link
                .fixture_item_move(&command)
                .ok_or("the drop sent something other than an item move")?,
        ),
        Err(_) => None,
    };
    if rx.try_recv().is_ok() {
        return Err("the drop sent a second command".into());
    }
    Ok(Dropped {
        request,
        asks_for_a_count: play.link.item_movement().prompt.is_some(),
    })
}

fn assert_moved(dropped: Dropped, count: Option<u32>) -> TestResult {
    let request = dropped.request.ok_or("the drop moved nothing")?;
    assert_eq!(request.source, 7.try_into()?, "the pile on the ground");
    assert_eq!(
        request.destination,
        ItemMoveDestination::Ground(WorldTilePosition {
            x: 102,
            y: 100,
            floor: 0,
        })
    );
    assert_eq!(request.count, count);
    assert!(!dropped.asks_for_a_count);
    Ok(())
}

#[test]
fn a_pile_dragged_to_another_ground_tile_moves_to_the_tile_under_the_release() -> TestResult {
    assert_moved(drag_two_tiles_east(false, ModifiersState::empty())?, None)
}

/// OTClient `gameinterface.lua:1664`: Ctrl moves the whole pile.
#[test]
fn a_ground_pile_released_with_control_moves_whole() -> TestResult {
    assert_moved(drag_two_tiles_east(true, ModifiersState::CONTROL)?, None)
}

/// OTClient `gameinterface.lua:1664`: Shift moves a single item.
#[test]
fn a_ground_pile_released_with_shift_moves_one_item() -> TestResult {
    assert_moved(drag_two_tiles_east(true, ModifiersState::SHIFT)?, Some(1))
}

/// Without a modifier the player is asked how many to move, and nothing moves before the answer.
#[test]
fn a_ground_pile_released_without_a_modifier_asks_for_the_count() -> TestResult {
    let dropped = drag_two_tiles_east(true, ModifiersState::empty())?;
    assert!(dropped.asks_for_a_count);
    assert!(dropped.request.is_none());
    Ok(())
}
