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
                    height: 116,
                },
                position: Vec2::new(62., 58.),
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

/// Up to 32 pixels per tile, where a click still finds the tile under the pointer.
#[test]
fn the_wheel_zooms_close_enough_to_see_single_tiles() -> TestResult {
    let mut app = fixture()?;
    let mut seen = Vec::new();
    for _ in 0..4 {
        wheel_up(&mut app)?;
        seen.push(camera(&app)?.3);
    }
    assert_eq!(seen, [-2, -4, -8, -8]);
    let owner = app.world().non_send::<HostOwner>();
    let view = &owner.play.as_ref().ok_or("play")?.view;
    // The player's tile has the 32 pixels in the middle.
    for (x, y, tile) in [
        (46, 42, (100, 200, 7)),
        (77, 73, (100, 200, 7)),
        (78, 42, (101, 200, 7)),
        (45, 74, (99, 201, 7)),
    ] {
        assert_eq!(view.minimap_position(x, y), Some(tile));
    }
    Ok(())
}

/// `uiminimap.lua:save` and `load`: the map opens at the zoom of the last session.
#[test]
fn the_zoom_is_the_same_after_the_next_login() -> TestResult {
    let mut app = fixture()?;
    activate(&mut app, "Zoom out")?;
    activate(&mut app, "Zoom out")?;
    assert_eq!(camera(&app)?.3, 4);
    app.world_mut().non_send_mut::<HostOwner>().play = None;
    app.update();
    let view = PlayView::new(oteryn_renderer::TileCoord::new(100, 200), 7, &[])?;
    assert_eq!(view.minimap_camera().3, 1);
    app.world_mut().non_send_mut::<HostOwner>().play = Some(ActivePlay {
        view,
        link: play_channel().0,
    });
    app.update();
    assert_eq!(camera(&app)?.3, 4);
    wheel_up(&mut app)?;
    let owner = app.world().non_send::<HostOwner>();
    assert_eq!(owner.settings.preferences.minimap_zoom, 2);
    Ok(())
}
