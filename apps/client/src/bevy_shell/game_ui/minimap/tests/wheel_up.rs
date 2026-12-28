//! The wheel turned up over the minimap: closer, and with Ctrl one floor deeper.
use super::*;
use bevy::{
    input::{mouse::MouseScrollUnit, touch::TouchPhase},
    picking::{
        backend::HitData,
        events::{Pointer, PointerScroll},
        pointer::{Location, PointerId},
    },
};

fn wheel_up(app: &mut App) -> TestResult {
    let entity = app
        .world_mut()
        .query_filtered::<Entity, With<MiniImage>>()
        .single(app.world())?;
    app.world_mut().trigger(PointerScroll {
        entity,
        pointer: Pointer::new(
            PointerId::Mouse,
            Location {
                target: bevy::camera::NormalizedRenderTarget::None {
                    width: 124,
                    height: 100,
                },
                position: Vec2::new(62., 50.),
            },
        ),
        unit: MouseScrollUnit::Line,
        x: 0.,
        y: 1.,
        hit: HitData::new(Entity::PLACEHOLDER, 0., None, None),
        phase: TouchPhase::Moved,
    });
    app.update();
    Ok(())
}

#[test]
fn wheel_up_zooms_in_and_with_ctrl_shows_the_floor_below() -> TestResult {
    let mut app = fixture()?;
    activate(&mut app, "Zoom out")?;
    assert_eq!(camera(&app)?, (100, 200, 7, 2, true));
    wheel_up(&mut app)?;
    assert_eq!(camera(&app)?, (100, 200, 7, 1, true));

    activate(&mut app, "Zoom out")?;
    app.world_mut()
        .resource_mut::<ButtonInput<KeyCode>>()
        .press(KeyCode::ControlLeft);
    wheel_up(&mut app)?;
    let (_, _, floor, zoom, _) = camera(&app)?;
    assert_eq!((floor, zoom), (8, 2), "the floor below, at the same zoom");
    Ok(())
}
