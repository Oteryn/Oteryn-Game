//! Where a received speech line is shown, and until when.
use super::*;
use bevy::{prelude::*, text::TextLayoutInfo};

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn bubbles(app: &mut App) -> Vec<(Entity, String)> {
    app.world_mut()
        .query_filtered::<(Entity, &Text2d), Without<crate::bevy_shell::text_outline::Outline>>()
        .iter(app.world())
        .map(|(entity, text)| (entity, text.0.clone()))
        .collect()
}

#[test]
fn received_speech_is_shown_over_its_tile_and_expires() -> TestResult {
    let (mut app, outbox) = bubble_app()?;
    assert!(bubbles(&mut app).is_empty());
    receive(&mut app, &outbox, vec![local("Ann", "hello", 12)], 1);
    let shown = bubbles(&mut app);
    let [(entity, text)] = shown.as_slice() else {
        return Err(format!("one speech bubble expected, not {shown:?}").into());
    };
    let entity = *entity;
    assert_eq!(text, "Ann says:\nhello");

    // A measured layout, without loading the font asset.
    let size = Vec2::new(80., 20.);
    app.world_mut()
        .entity_mut(entity)
        .insert(TextLayoutInfo { size, ..default() });
    app.update();
    assert_eq!(
        app.world().get::<TextColor>(entity).map(|paint| paint.0),
        Some(Color::srgb_u8(240, 240, 0))
    );
    let (tile, scene, zoom) = {
        let host = app
            .world()
            .non_send::<super::super::super::owner::HostOwner>();
        let view = host.play.as_ref().ok_or("play")?.view.scene().view();
        let (width, height) = view.viewport_px();
        (
            Vec2::from(view.tile_to_screen(oteryn_renderer::TileCoord::new(12, 2))),
            Vec2::new(width as f32, height as f32),
            view.tile_px() as f32 / 32.,
        )
    };
    let (screen, scale) = {
        let mut windows = app.world_mut().query::<&Window>();
        let window = windows.single(app.world())?;
        (
            Vec2::new(
                window.physical_width() as f32,
                window.physical_height() as f32,
            ),
            window.scale_factor(),
        )
    };
    let at = app
        .world()
        .get::<Transform>(entity)
        .ok_or("transform")?
        .translation;
    // The text's top left corner, from the scene's: the scene is centred in the window and the
    // world camera looks at the window's centre, with y up.
    let corner = Vec2::new(at.x * scale + screen.x / 2., screen.y / 2. - at.y * scale)
        - ((screen - scene) / 2.).floor();
    let middle = corner.x + WRAP_WIDTH_PX * scale / 2.;
    let bottom = corner.y + size.y * scale;
    assert!(
        (middle - (tile.x + 8. * zoom)).abs() < 0.01
            && (bottom - (tile.y - 10. * zoom - 9. * scale)).abs() < 0.01,
        "the text ends at {middle}, {bottom} over the tile at {tile:?}"
    );

    assert_eq!(
        app.world()
            .get::<TextLayout>(entity)
            .map(|text| text.justify),
        Some(Justify::Center)
    );

    // A short line is shown for three seconds.
    for (elapsed, count) in [(2_999, 1), (1, 0)] {
        app.world_mut()
            .resource_mut::<Time>()
            .advance_by(std::time::Duration::from_millis(elapsed));
        app.update();
        assert_eq!(bubbles(&mut app).len(), count);
    }
    Ok(())
}

/// A larger speech grows upwards: its middle and its lower edge stay over the speaker.
#[test]
fn speech_has_the_chosen_size_and_stays_over_its_speaker() -> TestResult {
    let mut places = Vec::new();
    for percent in [100, 150] {
        let (mut app, outbox) = bubble_app()?;
        {
            let mut host = app
                .world_mut()
                .non_send_mut::<super::super::super::owner::HostOwner>();
            let play = host.play.as_mut().ok_or("play")?;
            let mut preferences = play.view.preferences().clone();
            preferences.speech_scale = percent;
            play.view
                .set_preferences(preferences)
                .map_err(|error| format!("{error:?}"))?;
        }
        receive(&mut app, &outbox, vec![local("Ann", "hello", 12)], 1);
        let shown = bubbles(&mut app);
        let (entity, _) = shown.first().ok_or("text")?;
        let size = Vec2::new(80., 20.);
        app.world_mut()
            .entity_mut(*entity)
            .insert(TextLayoutInfo { size, ..default() });
        app.update();
        let place = app.world().get::<Transform>(*entity).ok_or("transform")?;
        let zoom = f32::from(percent) / 100.;
        assert_eq!(place.scale, Vec3::new(zoom, zoom, 1.));
        places.push(Vec2::new(
            place.translation.x + WRAP_WIDTH_PX / 2. * zoom,
            place.translation.y - size.y * zoom,
        ));
    }
    assert!((places[0] - places[1]).length() < 0.01, "{places:?}");
    Ok(())
}

#[test]
fn a_measured_text_has_a_black_edge_that_follows_its_words() -> TestResult {
    use crate::bevy_shell::text_outline::{COPIES, Outline};
    use bevy::sprite::Text2dShadow;
    let (mut app, outbox) = bubble_app()?;
    let edge = |app: &mut App| -> Vec<(String, Color, Color)> {
        let world = app.world_mut();
        world
            .query_filtered::<(&Text2d, &TextColor, &Text2dShadow), With<Outline>>()
            .iter(world)
            .map(|(text, paint, shadow)| (text.0.clone(), paint.0, shadow.color))
            .collect()
    };
    receive(&mut app, &outbox, vec![local("Ann", "hello", 12)], 1);
    let shown = bubbles(&mut app);
    let (entity, _) = shown.first().ok_or("text")?;
    // Nothing black may stand there before the text itself is measured and seen.
    assert!(edge(&mut app).is_empty());
    app.world_mut().entity_mut(*entity).insert(TextLayoutInfo {
        size: Vec2::new(80., 20.),
        ..default()
    });
    app.update();
    let black = |text: &str| vec![(text.to_owned(), Color::BLACK, Color::BLACK); COPIES.len()];
    assert_eq!(edge(&mut app), black("Ann says:\nhello"));
    receive(&mut app, &outbox, vec![local("Ann", "again", 12)], 2);
    assert_eq!(edge(&mut app), black("Ann says:\nhello\nagain"));
    Ok(())
}
