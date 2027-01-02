use crate::play::{PlayView, Pushed};
use oteryn_renderer::TileCoord;
use oteryn_client_ui::world_weather::Sky;
use oteryn_session::{ActorPosition, world_clock::WorldClock, world_weather::WorldWeather};
#[test]
fn weather_replaces_clears_and_tracks_floor_without_losing_light()
-> Result<(), oteryn_renderer::BatchError> {
    let mut view = PlayView::new(TileCoord::new(0, 0), 7, &[])?;
    view.apply_pushed(&Pushed {
        world_clock: Some(WorldClock {
            tibian_minute: 0,
            light_level: 128,
            light_color: 215,
        }),
        ..Pushed::default()
    })?;
    let map = view.scene().atlas().clone();
    let rain = |intensity| WorldWeather::Active {
        binding_token: [1; 32],
        absolute_slot: 0,
        kind: 3,
        intensity,
    };
    let weather = |view: &mut PlayView, world_weather| {
        view.apply_pushed(&Pushed {
            world_weather: Some(world_weather),
            ..Pushed::default()
        })
    };
    let floor = |view: &mut PlayView, floor| {
        view.apply_pushed(&Pushed {
            own: Some(ActorPosition { x: 0, y: 0, floor }),
            ..Pushed::default()
        })
    };
    assert_eq!(view.sky(), None);
    weather(&mut view, rain(1))?;
    assert_eq!(view.sky(), Some((Sky::Rain, 1)));
    weather(&mut view, rain(3))?;
    assert_eq!(view.sky(), Some((Sky::Rain, 3)));
    view.apply_pushed(&Pushed::default())?;
    assert_eq!(view.sky(), Some((Sky::Rain, 3)));
    floor(&mut view, 8)?;
    assert_eq!(view.sky(), None);
    floor(&mut view, 7)?;
    assert_eq!(view.sky(), Some((Sky::Rain, 3)));
    // The sprites keep their colours: the weather is a layer over the map.
    assert_eq!(view.scene().atlas(), &map);
    weather(&mut view, WorldWeather::Unavailable)?;
    assert_eq!(view.sky(), None);
    assert_eq!(view.world_clock_text().as_deref(), Some("00:00"));
    Ok(())
}

#[test]
fn weather_shows_on_signed_outdoor_floor_minus_7()
-> super::feature_0019_world_light::TestResult<()> {
    use super::feature_0019_world_light::{
        session_delta, signed_map_event, with_projection_runtime,
    };
    use oteryn_session::world_weather::{
        CAPABILITY_WORLD_WEATHER_V1, STATE_DOMAIN_WORLD_WEATHER, encode_world_weather,
    };

    with_projection_runtime(async {
        let mut view = PlayView::new(TileCoord::new(100, 200), 7, &[])?;
        let (link, _commands, outbox) = crate::play::play_channel();
        outbox.push(vec![signed_map_event(-7)]);
        view.tick(&link).map_err(|error| format!("{error:?}"))?;
        assert_eq!(view.floor(), -7);
        assert_eq!(view.sky(), None);

        let rain = WorldWeather::Active {
            binding_token: [1; 32],
            absolute_slot: 0,
            kind: 3,
            intensity: 2,
        };
        let encode = |weather| encode_world_weather(weather).map_err(|error| format!("{error:?}"));
        outbox.push(
            session_delta(
                CAPABILITY_WORLD_WEATHER_V1,
                STATE_DOMAIN_WORLD_WEATHER,
                &encode(WorldWeather::Unavailable)?,
                &encode(rain)?,
            )
            .await?,
        );
        view.tick(&link).map_err(|error| format!("{error:?}"))?;
        assert_eq!(view.sky(), Some((Sky::Rain, 2)));

        outbox.push(vec![signed_map_event(-8)]);
        view.tick(&link).map_err(|error| format!("{error:?}"))?;
        assert_eq!(view.floor(), -8);
        assert_eq!(view.sky(), None);
        Ok(())
    })
}

#[test]
fn no_weather_falls_under_a_roof() -> Result<(), oteryn_renderer::BatchError> {
    use super::feature_0019_world_light::signed_map_event;
    let oteryn_session::SessionEvent::WorldMapSnapshot(delta) = signed_map_event(7) else {
        return Err(oteryn_renderer::BatchError::InvalidView);
    };
    let open = delta.value;
    let at = open.header.origin;
    let mut roofed = open.clone();
    roofed.header.first_visible_floor = 6;
    for step in -1..=1 {
        let mut tile = open.tiles[0].clone();
        tile.position = ActorPosition {
            x: at.x + step,
            y: at.y + step,
            floor: 6,
        };
        roofed.tiles.push(tile);
    }
    let mut view = PlayView::new(TileCoord::new(at.x, at.y), 7, &[])?;
    let show = |view: &mut PlayView, map| {
        view.apply_pushed(&Pushed {
            map: Some(Box::new(map)),
            ..Pushed::default()
        })
    };
    show(&mut view, roofed)?;
    assert!(view.scene().has_roof());
    view.apply_pushed(&Pushed {
        world_weather: Some(WorldWeather::Active {
            binding_token: [1; 32],
            absolute_slot: 0,
            kind: 3,
            intensity: 3,
        }),
        ..Pushed::default()
    })?;
    assert_eq!(view.sky(), None);
    show(&mut view, open)?;
    assert!(!view.scene().has_roof());
    assert_eq!(view.sky(), Some((Sky::Rain, 3)));
    // The player can turn it off.
    let mut preferences = view.preferences().clone();
    preferences.graphics.weather = false;
    assert!(view.set_preferences(preferences).is_ok());
    assert_eq!(view.sky(), None);
    Ok(())
}

/// A street on floor 7 and a room of nine tiles in it, whose roof on floor 6 may be cut away.
fn street_with_a_room(
    own: i32,
    first_visible_floor: i16,
) -> Result<PlayView, oteryn_renderer::BatchError> {
    use super::feature_0019_world_light::signed_map_event;
    let oteryn_session::SessionEvent::WorldMapSnapshot(delta) = signed_map_event(7) else {
        return Err(oteryn_renderer::BatchError::InvalidView);
    };
    let mut map = delta.value;
    let sample = map.tiles[0].clone();
    let tile = |x, y, floor| {
        let mut tile = sample.clone();
        tile.position = ActorPosition { x, y, floor };
        tile
    };
    map.tiles = (193..=207)
        .flat_map(|y| (own - 9..=own + 9).map(move |x| (x, y)))
        .map(|(x, y)| tile(x, y, 7))
        .collect();
    map.tiles
        .extend(ROOM.iter().map(|&(x, y)| tile(x, y, 6)));
    map.header.origin.x = own;
    map.header.first_visible_floor = first_visible_floor;
    let mut view = PlayView::new(TileCoord::new(own, 200), 7, &[])?;
    view.apply_pushed(&Pushed {
        own: Some(map.header.origin),
        map: Some(Box::new(map)),
        world_weather: Some(WorldWeather::Active {
            binding_token: [1; 32],
            absolute_slot: 0,
            kind: 3,
            intensity: 3,
        }),
        ..Pushed::default()
    })?;
    Ok(view)
}

const ROOM: [(i32, i32); 9] = [
    (102, 199),
    (103, 199),
    (104, 199),
    (102, 200),
    (103, 200),
    (104, 200),
    (102, 201),
    (103, 201),
    (104, 201),
];

fn sheltered(view: &PlayView, margin: i32) -> Vec<(i32, i32)> {
    (view.scene().sheltered_tiles(margin).iter())
        .map(|tile| (tile.x, tile.y))
        .collect()
}

#[test]
fn the_room_beside_the_player_stays_dry_and_the_street_gets_the_rain()
-> Result<(), oteryn_renderer::BatchError> {
    // The player looks in through the door: the roof is cut away.
    let view = street_with_a_room(101, 7)?;
    assert!(!view.scene().has_roof());
    assert_eq!(view.sky(), Some((Sky::Rain, 3)));
    assert_eq!(sheltered(&view, 0), ROOM);
    Ok(())
}

#[test]
fn the_rain_stays_outside_while_the_player_is_in_the_room()
-> Result<(), oteryn_renderer::BatchError> {
    let view = street_with_a_room(103, 7)?;
    // The sky goes on over the street in sight.
    assert_eq!(view.sky(), Some((Sky::Rain, 3)));
    assert_eq!(sheltered(&view, 0), ROOM);
    Ok(())
}

#[test]
fn the_rain_falls_on_a_roof_that_is_drawn() -> Result<(), oteryn_renderer::BatchError> {
    // The roof is drawn one tile north west of the room, whose last row and column show.
    let view = street_with_a_room(98, 0)?;
    assert_eq!(
        sheltered(&view, 0),
        [(104, 199), (104, 200), (102, 201), (103, 201), (104, 201)]
    );
    Ok(())
}

#[test]
fn a_room_at_the_edge_is_known_before_it_slides_into_the_view()
-> Result<(), oteryn_renderer::BatchError> {
    let view = street_with_a_room(111, 7)?;
    assert_eq!(
        sheltered(&view, 0),
        [(104, 199), (104, 200), (104, 201)]
    );
    assert_eq!(sheltered(&view, 1).len(), 6);
    Ok(())
}
