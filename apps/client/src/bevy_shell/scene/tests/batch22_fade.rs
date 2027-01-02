//! The floor that hides or comes back: half of it shows at half of the fade.
use super::*;
use oteryn_session::world_map::{MapTile, in_window};

/// OTClient's floor fading time (`data_options.lua`, `floorFading`).
const FADE: Duration = Duration::from_millis(500);
/// A tile under the roof that the player never stands on.
const COVERED: (i32, i32) = (103, 101);

/// The tiles of the house of this file and the ground around it that are in view from `own`.
fn tiles_around(own: ActorPosition) -> Vec<MapTile> {
    let mut places = Vec::new();
    for y in 90..=111 {
        places.extend((88..=113).map(|x| ActorPosition { x, y, floor: 7 }));
    }
    for y in HOUSE.1 {
        places.extend(HOUSE.0.map(|x| ActorPosition {
            x: x + 1,
            y: y + 1,
            floor: 6,
        }));
    }
    places.retain(|place| in_window(own, *place));
    places.sort_by_key(tile_order);
    places
        .into_iter()
        .map(|place| tile(place, GROUND))
        .collect()
}

/// The house of this file, with the player in front of the west door.
fn village() -> Result<(Served, App), Error> {
    let (served, view, link) = Served::join(tiles_around(OWN), 0)?;
    let (width, height) = view.scene().view().viewport_px();
    let mut host = HostOwner::new(None).map_err(|error| error.to_string())?;
    host.play = Some(ActivePlay { view, link });
    let mut app = App::new();
    app.insert_non_send(host)
        .init_resource::<SceneCache>()
        .init_resource::<Time>()
        .init_resource::<Assets<Image>>()
        .init_resource::<Assets<Mesh>>()
        .init_resource::<Assets<ColorMaterial>>()
        .insert_resource(WorldViewport {
            origin: UVec2::ZERO,
            size: UVec2::new(width, height),
        })
        .add_systems(Update, project);
    app.world_mut().spawn((Window::default(), PrimaryWindow));
    app.update();
    Ok((served, app))
}

/// The server puts the player on `own`, from where this is the highest floor in sight.
fn step(
    served: &mut Served,
    app: &mut App,
    own: ActorPosition,
    first_visible: i16,
) -> Result<(), Error> {
    let player = actor(4, EntityKind::Player, own, 100);
    served.send_actors(own, Vec::new(), vec![player])?;
    let mut host = app.world_mut().non_send_mut::<HostOwner>();
    let play = host.play.as_mut().ok_or("play")?;
    if own.floor == play.view.map_center().2 {
        served.send_map(own, first_visible, Vec::new())?;
    } else {
        served.replace_map(own, first_visible, tiles_around(own))?;
    }
    served.tick_until("the step", &mut play.view, &play.link, |view| {
        view.map_center() == (own.x, own.y, own.floor)
            && view.scene().first_visible_floor() == first_visible
            && view.camera_offset(Instant::now()).is_none()
    })
}

/// Draws the frame `elapsed` after the last one: how much the roof over the covered tile shows.
fn roof(app: &mut App, elapsed: Duration) -> Result<f32, Error> {
    app.world_mut().resource_mut::<Time>().advance_by(elapsed);
    app.update();
    let open = layers(app, OUTSIDE)?;
    assert_ne!(open, 0, "no ground outside");
    match layers(app, COVERED)?.checked_sub(open) {
        Some(0) => Ok(0.),
        Some(1) => least_alpha(app, COVERED),
        other => Err(format!("{other:?} things over the covered tile").into()),
    }
}

/// How opaque the most transparent of the visible sprites on the tile is.
fn least_alpha(app: &mut App, (x, y): (i32, i32)) -> Result<f32, Error> {
    let host = app.world().non_send::<HostOwner>();
    let view = host.play.as_ref().ok_or("play")?.view.scene().view();
    let side = view.tile_px() as f32;
    let at = Vec2::from(view.tile_to_screen(TileCoord::new(x, y))) + Vec2::splat(side / 2.);
    let window = app.world().resource::<WorldViewport>().size.as_vec2();
    let center = Vec2::new(at.x - window.x / 2., window.y / 2. - at.y);
    let world = app.world_mut();
    Ok(world
        .query::<(&Sprite, &Transform)>()
        .iter(world)
        .filter(|(sprite, transform)| {
            sprite.custom_size == Some(Vec2::splat(side))
                && transform.translation.truncate().abs_diff_eq(center, 0.1)
        })
        .map(|(sprite, _)| sprite.color.alpha())
        .filter(|alpha| *alpha > 0.)
        .fold(1., f32::min))
}

fn shows(what: &str, shown: f32, expected: f32) {
    assert!(
        (shown - expected).abs() < 0.01,
        "{what}: the roof shows at {shown}, not at {expected}"
    );
}

/// `MapView::updateVisibleTiles`: going in fades the roof out and going out fades it in again,
/// but another floor under the player shows everything at once.
#[test]
fn a_roof_is_half_transparent_at_half_of_its_fade() -> Result<(), Error> {
    fn scenario() -> Result<(), Error> {
        let (mut served, mut app) = village()?;
        let door = ActorPosition { x: 101, ..OWN };
        shows("outside", roof(&mut app, Duration::ZERO)?, 1.);
        for (what, own, first_visible, states) in [
            ("in", door, 7, [1., 0.5, 0.]),
            ("out", OWN, 0, [0., 0.5, 1.]),
        ] {
            step(&mut served, &mut app, own, first_visible)?;
            for (elapsed, expected) in [Duration::ZERO, FADE / 2, FADE / 2].into_iter().zip(states)
            {
                shows(what, roof(&mut app, elapsed)?, expected);
            }
        }

        step(&mut served, &mut app, door, 7)?;
        shows("in again", roof(&mut app, FADE)?, 0.);
        let upstairs = ActorPosition {
            x: 102,
            y: 101,
            floor: 6,
        };
        step(&mut served, &mut app, upstairs, 0)?;
        shows("upstairs", roof(&mut app, Duration::ZERO)?, 1.);
        Ok(())
    }
    on_large_stack(scenario)
}

/// The Floor Fading slider of OTClient: twice the time is half as fast, and zero is at once.
#[test]
fn the_player_chooses_how_long_a_roof_fades() -> Result<(), Error> {
    fn scenario() -> Result<(), Error> {
        let door = ActorPosition { x: 101, ..OWN };
        for (fade_ms, elapsed, expected) in [(1000, FADE, 0.5), (0, Duration::ZERO, 0.)] {
            let (mut served, mut app) = village()?;
            let mut host = app.world_mut().non_send_mut::<HostOwner>();
            let play = host.play.as_mut().ok_or("play")?;
            let mut preferences = play.view.preferences().clone();
            preferences.graphics.floor_fade_ms = fade_ms;
            play.view
                .set_preferences(preferences)
                .map_err(|error| format!("{error:?}"))?;
            shows("outside", roof(&mut app, Duration::ZERO)?, 1.);
            step(&mut served, &mut app, door, 7)?;
            shows("in", roof(&mut app, elapsed)?, expected);
        }
        Ok(())
    }
    on_large_stack(scenario)
}
