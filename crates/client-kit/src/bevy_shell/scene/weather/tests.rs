use super::*;
use crate::play::{PlayView, Pushed, play_channel};
use oteryn_session::{ActorPosition, world_weather::WorldWeather};
use std::time::Duration;

type TestResult = Result<(), Box<dyn std::error::Error>>;

#[test]
fn a_sky_comes_and_goes_softly_and_never_turns_into_another() {
    let mut shown = Shown::default();
    shown.follow(Some((Sky::Rain, 3)), 1.);
    assert_eq!((shown.sky, shown.strength), (Some(Sky::Rain), 0.5));
    shown.follow(Some((Sky::Rain, 3)), 5.);
    assert_eq!(shown.strength, 1.);
    // The rain ends before the snow begins.
    shown.follow(Some((Sky::Snow, 3)), 1.);
    assert_eq!((shown.sky, shown.strength), (Some(Sky::Rain), 0.5));
    shown.follow(Some((Sky::Snow, 3)), 1.);
    assert_eq!(shown.sky, None);
    shown.follow(Some((Sky::Snow, 3)), 1.);
    assert_eq!((shown.sky, shown.strength), (Some(Sky::Snow), 0.5));
}

#[test]
fn the_weather_stays_in_the_world_while_the_player_walks() -> TestResult {
    let corner_at = |x: i32, camera: f32| -> Result<Vec2, oteryn_renderer::BatchError> {
        let view = TileView::new(TileCoord::new(x - 7, 195), 32, 15, 11)?;
        Ok(corner(&view, (x, 200, 7), [camera, 0.]))
    };
    let start = corner_at(300, 0.)?;
    assert_eq!(start, Vec2::new(300. - 7. - 256., 195.));
    // Half a step: the map is drawn half a tile to the left.
    assert_eq!(corner_at(300, -16.)?, start + Vec2::new(0.5, 0.));
    assert_eq!(corner_at(301, 0.)?, start + Vec2::X);
    // Every 256 tiles the place starts again, where the shader draws the same.
    assert_eq!(
        corner_at(511, 0.)? - corner_at(512, 0.)?,
        Vec2::new(255., 0.)
    );
    Ok(())
}

#[test]
fn the_weather_lies_on_the_picture_until_the_player_turns_it_off() -> TestResult {
    let (link, _commands, _events) = play_channel();
    link.use_shared_frontend();
    let mut view = PlayView::new(TileCoord::new(100, 100), 7, &[])?;
    view.use_shared_frontend();
    view.apply_pushed(&Pushed {
        own: Some(ActorPosition {
            x: 100,
            y: 100,
            floor: 7,
        }),
        world_weather: Some(WorldWeather::Active {
            binding_token: [1; 32],
            absolute_slot: 0,
            kind: 5,
            intensity: 3,
        }),
        ..Pushed::default()
    })?;
    let mut host = HostOwner::new(None)?;
    host.play = Some(super::super::super::owner::ActivePlay { view, link });
    let mut app = App::new();
    app.insert_non_send(host)
        .init_resource::<Time>()
        .init_resource::<Assets<Mesh>>()
        .init_resource::<Assets<WeatherMaterial>>();
    systems(&mut app);
    let place = Transform::from_xyz(-12., 30., -1.).with_scale(Vec3::new(480., 352., 1.));
    app.world_mut().spawn((Picture, place));
    let step = |app: &mut App| {
        app.world_mut()
            .resource_mut::<Time>()
            .advance_by(Duration::from_secs(1));
        app.update();
    };
    step(&mut app);
    let world = app.world_mut();
    let (at, visibility, material) = world
        .query_filtered::<(&Transform, &Visibility, &MeshMaterial2d<WeatherMaterial>), With<Weather>>()
        .single(world)?;
    assert_eq!(*visibility, Visibility::Visible);
    assert_eq!(at.translation, Vec3::new(-12., 30., DEPTH));
    assert_eq!(at.scale, place.scale);
    let look = world
        .resource::<Assets<WeatherMaterial>>()
        .get(&material.0)
        .ok_or("the material")?
        .look;
    assert_eq!((look.state.x, look.state.y), (number(Sky::Fog), 0.5));
    assert_eq!((look.place.z, look.place.w), (15., 11.));

    {
        let mut host = world.non_send_mut::<HostOwner>();
        let view = &mut host.play.as_mut().ok_or("play")?.view;
        let mut preferences = view.preferences().clone();
        preferences.graphics.weather = false;
        view.set_preferences(preferences)?;
    }
    step(&mut app);
    step(&mut app);
    let world = app.world_mut();
    let visibility = world
        .query_filtered::<&Visibility, With<Weather>>()
        .single(world)?;
    assert_eq!(*visibility, Visibility::Hidden);
    Ok(())
}
