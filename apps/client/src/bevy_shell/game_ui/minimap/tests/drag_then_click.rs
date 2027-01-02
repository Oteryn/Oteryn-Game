//! Window mouse events through the real picking chain: a pan never walks, the next click does.
use super::*;
use crate::{bevy_shell::game_ui::pointer_layout, combat_input::PlayCommand};
use bevy::{
    input::{
        ButtonState,
        mouse::{MouseButton, MouseButtonInput},
    },
    window::{CursorMoved, PrimaryWindow, WindowEvent},
};

fn move_to(app: &mut App, window: Entity, point: Vec2) -> TestResult {
    app.world_mut()
        .get_mut::<Window>(window)
        .ok_or("window")?
        .set_cursor_position(Some(point));
    app.world_mut()
        .write_message(WindowEvent::CursorMoved(CursorMoved {
            window,
            position: point,
            delta: None,
        }));
    app.update();
    Ok(())
}
fn left(app: &mut App, window: Entity, state: ButtonState) {
    button(app, window, MouseButton::Left, state);
}
fn button(app: &mut App, window: Entity, button: MouseButton, state: ButtonState) {
    app.world_mut()
        .write_message(WindowEvent::MouseButtonInput(MouseButtonInput {
            button,
            state,
            window,
        }));
    app.update();
}
/// The commands of the frame, with those its tick takes from the input queue.
fn sent(
    app: &mut App,
    commands: &mut tokio::sync::mpsc::UnboundedReceiver<PlayCommand>,
) -> Result<Vec<PlayCommand>, Box<dyn std::error::Error>> {
    let mut owner = app.world_mut().non_send_mut::<HostOwner>();
    let play = owner.play.as_mut().ok_or("play")?;
    play.view
        .tick(&play.link)
        .map_err(|error| format!("{error:?}"))?;
    Ok(std::iter::from_fn(|| commands.try_recv().ok()).collect())
}

#[test]
fn a_click_after_a_minimap_drag_walks_to_the_tile_now_under_the_pointer() -> TestResult {
    let (link, mut commands, outbox) = play_channel();
    outbox.bevy_target_walk_selected();
    let mut app = fixture_with_link(link)?;
    enable_live_minimap(
        &mut app
            .world_mut()
            .non_send_mut::<HostOwner>()
            .play
            .as_mut()
            .ok_or("play")?
            .view,
    )?;
    app.add_systems(Update, crate::bevy_shell::ui::toolbar::project_toolbar);
    pointer_layout::install(&mut app, UVec2::new(1280, 720));
    app.update();
    app.update();
    let image = app
        .world_mut()
        .query_filtered::<Entity, With<MiniImage>>()
        .single(app.world())?;
    let centre = pointer_layout::center(&app, image)?;
    pointer_layout::hit(&mut app, centre, image)?;
    // The pointer that `hit` left is the mouse; Startup already ran, so no second one appears.
    app.add_message::<WindowEvent>()
        .add_message::<bevy::input::touch::TouchInput>()
        .add_plugins((
            bevy::picking::input::PointerInputPlugin,
            bevy::picking::PickingPlugin,
            bevy::picking::InteractionPlugin,
        ));
    let window = app
        .world_mut()
        .query_filtered::<Entity, With<PrimaryWindow>>()
        .single(app.world())?;
    let width = app
        .world()
        .get::<ComputedNode>(image)
        .ok_or("image layout")?
        .size()
        .x;
    // Four map pixels are one tile: ten and a half tiles to the west pan ten to the east.
    let dragged = centre - Vec2::X * (42. * width / SIZE.x as f32);

    move_to(&mut app, window, centre)?;
    left(&mut app, window, ButtonState::Pressed);
    move_to(&mut app, window, dragged)?;
    // The other button in the middle of the pan does not make a click of it.
    button(&mut app, window, MouseButton::Right, ButtonState::Pressed);
    left(&mut app, window, ButtonState::Released);
    let early = sent(&mut app, &mut commands)?;
    assert!(early.is_empty(), "the drag walked: {early:?}");
    assert_eq!(camera(&app)?, (110, 200, 7, 1, false));
    // Released beside the map, so its menu stays closed.
    move_to(&mut app, window, Vec2::splat(5.))?;
    button(&mut app, window, MouseButton::Right, ButtonState::Released);

    move_to(&mut app, window, centre)?;
    left(&mut app, window, ButtonState::Pressed);
    left(&mut app, window, ButtonState::Released);
    assert_eq!(
        sent(&mut app, &mut commands)?,
        vec![PlayCommand::TargetWalk(oteryn_session::ActorPosition {
            x: 110,
            y: 200,
            floor: 7,
        })]
    );
    Ok(())
}

#[test]
fn a_click_without_server_walking_says_so_and_sends_nothing() -> TestResult {
    use bevy::picking::{
        backend::HitData,
        events::Pointer,
        pointer::{Location, PointerButton, PointerId},
    };
    let (link, mut commands, _outbox) = play_channel();
    let mut app = fixture_with_link(link)?;
    enable_live_minimap(
        &mut app
            .world_mut()
            .non_send_mut::<HostOwner>()
            .play
            .as_mut()
            .ok_or("play")?
            .view,
    )?;
    app.update();
    let image = app
        .world_mut()
        .query_filtered::<Entity, With<MiniImage>>()
        .single(app.world())?;
    app.world_mut()
        .entity_mut(image)
        .insert(RelativeCursorPosition {
            normalized: Some(Vec2::new(0.25, -0.25)),
            ..default()
        });
    app.world_mut().trigger(PointerClick {
        entity: image,
        pointer: Pointer::new(
            PointerId::Mouse,
            Location {
                target: bevy::camera::NormalizedRenderTarget::None {
                    width: 100,
                    height: 100,
                },
                position: Vec2::ZERO,
            },
        ),
        button: PointerButton::Primary,
        hit: HitData::new(Entity::PLACEHOLDER, 0., None, None),
        duration: std::time::Duration::ZERO,
        count: 1,
    });
    // The tick after the refused walk projects its message.
    for _ in 0..2 {
        assert!(
            !sent(&mut app, &mut commands)?
                .iter()
                .any(|command| matches!(command, PlayCommand::TargetWalk(_)))
        );
    }
    let owner = app.world().non_send::<HostOwner>();
    let view = &owner.play.as_ref().ok_or("play")?.view;
    assert!(view.hud_status().contains("Server walking unavailable"));
    let own = view.own_position();
    assert_eq!((own.x, own.y, own.floor), (100, 200, 7));
    Ok(())
}
