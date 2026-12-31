//! A minimap click walks at most 250 tiles, as in OTClient's `uiminimap.lua`.
use super::*;
use crate::{bevy_shell::game_ui::pointer_layout, combat_input::PlayCommand};
use bevy::{
    input::{
        ButtonState,
        mouse::{MouseButton, MouseButtonInput},
    },
    window::{CursorMoved, PrimaryWindow, WindowEvent},
};
use std::time::{Duration, Instant};

const REFUSAL: &str = "Destination is out of range.";

/// Moves the mouse to the point and clicks there.
fn click(app: &mut App, window: Entity, point: Vec2) -> TestResult {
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
    for state in [ButtonState::Pressed, ButtonState::Released] {
        app.world_mut()
            .write_message(WindowEvent::MouseButtonInput(MouseButtonInput {
                button: MouseButton::Left,
                state,
                window,
            }));
        app.update();
    }
    Ok(())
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

/// The colour of the refusal on the screen.
fn refusal(app: &mut App) -> Option<Color> {
    let world = app.world_mut();
    world
        .query_filtered::<(&Text, &TextColor), Without<crate::bevy_shell::text_outline::Outline>>()
        .iter(world)
        .find_map(|(text, colour)| (text.0 == REFUSAL).then_some(colour.0))
}

#[test]
fn a_minimap_click_beyond_250_tiles_is_refused_with_a_text() -> TestResult {
    let (link, mut commands, outbox) = play_channel();
    outbox.bevy_target_walk_selected();
    let mut app = fixture_with_link(link)?;
    {
        let mut owner = app.world_mut().non_send_mut::<HostOwner>();
        let view = &mut owner.play.as_mut().ok_or("play")?.view;
        enable_live_minimap(view)?;
        view.bevy_explored_row(350);
    }
    app.add_systems(Update, crate::bevy_shell::ui::toolbar::project_toolbar);
    pointer_layout::install(&mut app, UVec2::new(1280, 720));
    app.update();
    app.update();
    // The player stands at (100, 200); the camera goes 250 tiles to the east.
    for (label, times) in [("Zoom out", 3), ("E", 6), ("Zoom in", 3), ("E", 2)] {
        for _ in 0..times {
            activate(&mut app, label)?;
        }
    }
    assert_eq!(camera(&app)?, (350, 200, 7, 1, false));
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
    // Four map pixels are one tile.
    let tile = Vec2::X * (4. * width / SIZE.x as f32);

    click(&mut app, window, centre + tile)?;
    let far = sent(&mut app, &mut commands)?;
    assert!(far.is_empty(), "251 tiles away: {far:?}");
    let end = Instant::now() + Duration::from_secs(30);
    let colour = loop {
        app.update();
        if let Some(colour) = refusal(&mut app) {
            break colour;
        }
        if Instant::now() >= end {
            return Err("the refused click shows no text".into());
        }
    };
    // The original's status messages are not pure white.
    assert_eq!(colour, Color::srgb_u8(240, 240, 240));

    click(&mut app, window, centre)?;
    assert_eq!(
        sent(&mut app, &mut commands)?,
        [PlayCommand::TargetWalk(oteryn_session::ActorPosition {
            x: 112,
            y: 200,
            floor: 7,
        })],
        "the first piece of the way to a tile exactly 250 tiles away"
    );
    Ok(())
}
