//! An inventory drag released on the world while the own step still scrolls the map.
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
        events::{PointerDragDrop, PointerDragStart, PointerPress},
        hover::HoverMap,
        pointer::{PointerButton, PointerId},
    },
    window::PrimaryWindow,
    winit::RawWinitWindowEvent,
};
use oteryn_session::{
    AppliedDelta, CommandStatus, StepDisposition, StepOutcome, WorldSpatialObservation,
};
use std::time::Instant;
use winit::{
    dpi::PhysicalPosition,
    event::{DeviceId, ElementState, WindowEvent},
    window::WindowId,
};

/// The tile the player sees under the pointer at the drop.
const TARGET: TileCoord = TileCoord::new(103, 101);

fn no_hit() -> HitData {
    HitData::new(Entity::PLACEHOLDER, 0., None, None)
}
/// Publishes the picking pointer and hover, then the raw cursor move to the same pixel.
fn aim(app: &mut App, window: Entity, target: Entity, point: Vec2) {
    current_pointer(app, window, point, 1.);
    let mut hover = app.world_mut().resource_mut::<HoverMap>();
    let hits = hover.entry(PointerId::Mouse).or_default();
    hits.clear();
    hits.insert(target, no_hit());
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
fn raw(app: &mut App, event: WindowEvent) {
    app.world_mut().write_message(RawWinitWindowEvent {
        window_id: WindowId::dummy(),
        event,
    });
}
/// A slow accepted step east: the server is at 101,100, the camera still near 100,100.
fn start_step(view: &mut PlayView) -> TestResult {
    view.apply(&StepOutcome {
        command_id: 1,
        status: CommandStatus::Accepted,
        disposition: StepDisposition::Moved,
        step_wait_ms: 60_000,
        result_server_sequence: 1,
        world_spatial_delta: Some(AppliedDelta {
            server_sequence: 2,
            base_revision: 1,
            new_revision: 2,
            value: WorldSpatialObservation {
                content_generation: [0; 32],
                actor_position: ActorPosition {
                    x: 101,
                    y: 100,
                    floor: 0,
                },
            },
        }),
        world_object_overlay_delta: None,
        gate_message_id: None,
    })?;
    Ok(())
}
/// The physical centre of `TARGET` as drawn mid-step.
fn drawn_target(
    view: &PlayView,
    viewport: WorldViewport,
) -> Result<Vec2, Box<dyn std::error::Error>> {
    let offset = view
        .camera_offset(Instant::now())
        .ok_or("the step is already over")?;
    let scene = view.scene().view();
    let at_rest =
        Vec2::from_array(scene.tile_to_screen(TARGET)) + Vec2::splat(scene.tile_px() as f32 / 2.);
    let local = (at_rest + Vec2::from_array(offset)).round();
    let pick = |point: Vec2| view.click_tile(f64::from(point.x), f64::from(point.y));
    if pick(local) != Some(TARGET) || pick(at_rest.round()) == Some(TARGET) {
        return Err(format!("geometry: offset {offset:?} does not move {TARGET:?}").into());
    }
    let (w, h) = scene.viewport_px();
    Ok(viewport.origin.as_vec2() + viewport.scene_offset(UVec2::new(w, h)) + local)
}

#[test]
fn an_inventory_drag_while_walking_drops_on_the_tile_under_the_pointer() -> TestResult {
    let (mut owner, ui, gesture, viewport, _, mut rx) = fixture(false, false)?;
    let generation = owner.generation();
    let point = {
        let view = &mut owner.play.as_mut().ok_or("play")?.view;
        start_step(view)?;
        drawn_target(view, viewport)?
    };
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
    let world = app
        .world_mut()
        .spawn((WorldRegion, Node::default()))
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
    let start = Vec2::new(20., 20.);
    let source = app
        .world_mut()
        .spawn((
            Slot {
                generation,
                location: Location::Inventory,
                item: Some(super::super::super::tests::entry(8, 9)?),
                destination: None,
            },
            Node::default(),
            ComputedNode {
                size: Vec2::splat(32.),
                ..default()
            },
            UiGlobalTransform::from_translation(start),
        ))
        .observe(super::super::super::actions::drag_start)
        .id();
    aim(&mut app, window, source, start);
    // The router drops the input of the frame that admits a session.
    app.update();

    aim(&mut app, window, source, start);
    app.world_mut().trigger(PointerPress {
        entity: source,
        pointer: picking_tests::pointer(window, start, 1.),
        button: PointerButton::Primary,
        hit: no_hit(),
        count: 1,
    });
    left(&mut app, ElementState::Pressed);
    app.update();

    app.world_mut().trigger(PointerDragStart {
        entity: source,
        pointer: picking_tests::pointer(window, start, 1.),
        button: PointerButton::Primary,
        hit: no_hit(),
    });
    aim(&mut app, window, world, point);
    app.update();
    assert!(rx.try_recv().is_err(), "the drag alone moves nothing");

    app.world_mut().trigger(PointerDragDrop {
        entity: world,
        dropped: source,
        pointer: picking_tests::pointer(window, point, 1.),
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
    assert!(
        play.view.camera_offset(Instant::now()).is_some(),
        "the step ended before the drop"
    );
    let request = play
        .link
        .fixture_item_move(&rx.try_recv()?)
        .ok_or("ground drop missing")?;
    assert_eq!(request.source, 8.try_into()?);
    assert_eq!(
        request.destination,
        ItemMoveDestination::Ground(oteryn_session::item_movement::WorldTilePosition {
            x: TARGET.x,
            y: TARGET.y,
            floor: 0,
        })
    );
    assert!(rx.try_recv().is_err());
    Ok(())
}
