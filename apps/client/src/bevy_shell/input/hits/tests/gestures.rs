//! Raw winit gestures over the shared world fixture, aimed at a world tile.
use super::*;
use oteryn_renderer::TileCoord;
use oteryn_session::{
    ActorPosition, EntityDetail, EntityKind, EntityRef, StepDirection, WorldSpatialEntity,
};
use winit::keyboard::ModifiersState;

pub(super) type Checked<T> = Result<T, Box<dyn std::error::Error>>;

pub(super) const FLOOR: i16 = 7;

pub(super) fn position(x: i32, y: i32) -> ActorPosition {
    ActorPosition { x, y, floor: FLOOR }
}

pub(super) fn actor(kind: EntityKind, x: i32, y: i32) -> WorldSpatialEntity {
    WorldSpatialEntity {
        motion: None,
        display_name: None,
        kind,
        entity: EntityRef {
            identity: [4; 16],
            generation: 8,
        },
        position: position(x, y),
        detail: EntityDetail::Actor {
            direction: StepDirection::South,
            appearance_ref: 1,
            health_percent: 100,
        },
    }
}

pub(super) fn place(view: &mut PlayView, entity: WorldSpatialEntity) -> TestResult {
    *view = view.clone().with_entities(vec![entity])?;
    Ok(())
}

/// The physical centre of a tile at rest; an error when the fixture does not map it back.
pub(super) fn tile_point(f: &Fixture, x: i32, y: i32) -> Checked<Vec2> {
    let viewport = *f.app.world().resource::<WorldViewport>();
    let owner = f.app.world().non_send::<HostOwner>();
    let play = &owner.play.as_ref().ok_or("play")?.view;
    let scene = play.scene().view();
    let (w, h) = scene.viewport_px();
    let tile = TileCoord::new(x, y);
    let local =
        Vec2::from_array(scene.tile_to_screen(tile)) + Vec2::splat(scene.tile_px() as f32 / 2.);
    if play.click_tile(f64::from(local.x), f64::from(local.y)) != Some(tile) {
        return Err(format!("geometry: {local:?} is not on tile {x},{y}").into());
    }
    Ok(viewport.origin.as_vec2() + viewport.scene_offset(UVec2::new(w, h)) + local)
}

/// One frame: the mouse reaches the tile, then the button changes there.
pub(super) fn button(
    f: &mut Fixture,
    (x, y): (i32, i32),
    state: ElementState,
    button: MouseButton,
) -> TestResult {
    let point = tile_point(f, x, y)?;
    final_pointer(f, point)?;
    cursor(&mut f.app, f64::from(point.x), f64::from(point.y));
    f.app.world_mut().write_message(RawWinitWindowEvent {
        window_id: WindowId::dummy(),
        event: WindowEvent::MouseInput {
            device_id: DeviceId::dummy(),
            state,
            button,
        },
    });
    f.app.update();
    Ok(())
}

pub(super) fn press(f: &mut Fixture, tile: (i32, i32), which: MouseButton) -> TestResult {
    button(f, tile, ElementState::Pressed, which)
}

pub(super) fn release(f: &mut Fixture, tile: (i32, i32), which: MouseButton) -> TestResult {
    button(f, tile, ElementState::Released, which)
}

/// The operating system reports held modifiers on their own, before the click.
pub(super) fn hold(f: &mut Fixture, modifiers: ModifiersState) {
    f.app.world_mut().write_message(RawWinitWindowEvent {
        window_id: WindowId::dummy(),
        event: WindowEvent::ModifiersChanged(modifiers.into()),
    });
}

pub(super) fn scheme(f: &mut Fixture, scheme: crate::play::MouseScheme) {
    f.app
        .world_mut()
        .non_send_mut::<HostOwner>()
        .settings
        .preferences
        .controls
        .scheme = scheme;
}

/// The commands sent so far, without the frame's tick.
pub(super) fn sent_at_once(f: &mut Fixture) -> Vec<PlayCommand> {
    std::iter::from_fn(|| f.commands.try_recv().ok()).collect()
}

/// The commands sent so far, with the ones the frame's tick takes from the input queue.
pub(super) fn sent(f: &mut Fixture) -> Checked<Vec<PlayCommand>> {
    {
        let mut owner = f.app.world_mut().non_send_mut::<HostOwner>();
        let play = owner.play.as_mut().ok_or("play")?;
        play.view
            .tick(&play.link)
            .map_err(|error| format!("{error:?}"))?;
    }
    Ok(sent_at_once(f))
}
